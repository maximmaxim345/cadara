//! The times and sizes both the desktop app and the web app keep to.

use std::time::Duration;

/// How long connecting to a service may take.
pub const PATIENCE: Duration = Duration::from_secs(10);
/// The same for a host on the local network.
#[cfg(not(target_arch = "wasm32"))]
pub const PATIENCE_NEARBY: Duration = Duration::from_secs(3);
/// How long a service may say nothing.
pub const SILENT_FOR: Duration = Duration::from_secs(75);
/// How long to look for addresses of this device. The rest are left out.
pub const GATHERING: Duration = Duration::from_secs(2);
/// How long a connection may take once both sides are described.
pub const CONNECTING: Duration = Duration::from_secs(20);
/// How long the other side may take to answer, as long as a service keeps an introduction.
pub const ANSWERING: Duration = Duration::from_secs(120);
/// How long the last messages may take when a connection is closed.
pub const LAST_WORDS: Duration = Duration::from_secs(2);
/// How long a disturbed connection may take to come back before it counts as lost.
pub const LOST: Duration = Duration::from_secs(10);
/// Above this many unsent bytes a connection takes no more, half of them in `WebRTC`.
pub const MOST_UNSENT: usize = 1024 * 1024;
