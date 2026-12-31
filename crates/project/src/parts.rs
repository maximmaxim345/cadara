//! Work that awaits a pause between its parts, for callers without threads.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

/// The result of `work`, whose pauses return at once.
pub fn whole<T>(work: impl Future<Output = T>) -> T {
    match pin!(work).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(done) => done,
        Poll::Pending => unreachable!("no pause waits"),
    }
}
