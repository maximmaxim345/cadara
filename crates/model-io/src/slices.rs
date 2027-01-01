//! Work that can pause, where a page has to draw in between.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

/// What `work` comes to, which waits for nothing.
///
/// # Panics
/// Panics when it waits.
pub fn at_once<T>(work: impl Future<Output = T>) -> T {
    match pin!(work).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(done) => done,
        Poll::Pending => panic!("the work waits for something"),
    }
}
