//! What the tests in a browser share.
#![allow(dead_code)]

use connection::{Connection, ConnectionEvent, Ice, Network};
use joining::Description;
use js_sys::{Date, Promise};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;
use wasm_bindgen_futures::JsFuture;

/// Longer than anything in a test takes, also on a busy machine.
const PATIENCE: f64 = 40_000.0;

/// Tells when a [`Network`] has something to pump.
pub struct Bell(Arc<AtomicU32>);

pub fn network() -> (Network, Bell) {
    let rang = Arc::new(AtomicU32::new(0));
    let ring = Arc::clone(&rang);
    let wake = Arc::new(move || {
        ring.fetch_add(1, Ordering::Relaxed);
    });
    (Network::new(wake).unwrap(), Bell(rang))
}

pub async fn sleep(time: Duration) {
    let time = i32::try_from(time.as_millis()).unwrap();
    let timer = Promise::new(&mut |done, _| {
        let window = web_sys::window().unwrap();
        window
            .set_timeout_with_callback_and_timeout_and_arguments_0(&done, time)
            .unwrap();
    });
    JsFuture::from(timer).await.unwrap();
}

impl Bell {
    /// Rings it for something else than a [`Network`].
    pub fn ring(&self) -> impl Fn() + Clone + Send + 'static {
        let rang = Arc::clone(&self.0);
        move || {
            rang.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Calls `look` once and then only when it rang, until it finds what the test waits for.
    pub async fn wait<T>(&self, what: &str, mut look: impl FnMut() -> Option<T>) -> T {
        let end = Date::now() + PATIENCE;
        loop {
            let before = self.0.load(Ordering::Relaxed);
            if let Some(found) = look() {
                return found;
            }
            while self.0.load(Ordering::Relaxed) == before {
                assert!(Date::now() < end, "waited in vain: {what}");
                sleep(Duration::from_millis(1)).await;
            }
        }
    }
}

/// The next event of `connection`.
pub async fn event(bell: &Bell, connection: &mut Connection) -> ConnectionEvent {
    bell.wait("an event", || connection.event()).await
}

/// The next description of `connection`.
pub async fn described(bell: &Bell, connection: &mut Connection) -> Description {
    match event(bell, connection).await {
        ConnectionEvent::Described(own) => own,
        event => panic!("{event:?}"),
    }
}

/// Two connections that know of each other, after `change` had the two descriptions.
pub async fn pair(
    network: &Network,
    bell: &Bell,
    ice: &Ice,
    change: impl Fn(Description) -> Description,
) -> [Connection; 2] {
    let mut guest = Connection::offer(network, ice.clone());
    let offer = change(described(bell, &mut guest).await);
    let mut host = Connection::answer(network, ice.clone(), offer);
    guest.accept(change(described(bell, &mut host).await));
    [guest, host]
}
