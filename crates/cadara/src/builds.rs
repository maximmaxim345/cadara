//! Builds models and computes background outputs of the viewport away from
//! the drawing thread (natively on threads, on the web in a Web Worker), and
//! wakes the app when one lands.

use crate::Message;
use iced::futures::channel::mpsc;
use iced::futures::{Stream, StreamExt};
use model_cache::ModelCache;
use std::sync::{Arc, Mutex};

/// Where landed builds wake the app, once its subscription runs.
static WAKE: Mutex<Option<mpsc::UnboundedSender<()>>> = Mutex::new(None);

/// What waits for the next landing.
#[cfg(target_arch = "wasm32")]
static WAITING: Mutex<Vec<iced::futures::channel::oneshot::Sender<()>>> = Mutex::new(Vec::new());

/// The model cache of a project the app opens.
pub fn model_cache() -> Arc<ModelCache> {
    #[cfg(not(target_arch = "wasm32"))]
    return Arc::new(ModelCache::in_background(
        modules::kinds(),
        Arc::new(Threads),
    ));
    #[cfg(target_arch = "wasm32")]
    crate::worker::model_cache().unwrap_or_else(|| Arc::new(ModelCache::new(modules::kinds())))
}

/// Runs the background outputs of a viewport.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawner() -> Arc<dyn computegraph::Spawn> {
    Arc::new(Threads)
}

/// Wakes the app whenever a build or background output lands, which redraws what showed a stand-in.
pub fn subscription() -> iced::Subscription<Message> {
    iced::Subscription::run(landing_messages)
}

fn landing_messages() -> impl Stream<Item = Message> {
    landings().map(|()| Message::ModelLanded)
}

pub fn wake() {
    if let Some(wake) = &*WAKE.lock().expect("no wake panics while holding the lock") {
        let _ = wake.unbounded_send(());
    }
    #[cfg(target_arch = "wasm32")]
    for waiting in WAITING
        .lock()
        .expect("no wake panics while holding the lock")
        .drain(..)
    {
        let _ = waiting.send(());
    }
}

/// Resolves at the first landing after this call.
#[cfg(target_arch = "wasm32")]
pub fn landed() -> impl std::future::Future<Output = ()> {
    let (waiting, landed) = iced::futures::channel::oneshot::channel();
    WAITING
        .lock()
        .expect("no wake panics while holding the lock")
        .push(waiting);
    async move {
        let _ = landed.await;
    }
}

/// Yields once for every landing from now on, in place of the stream an earlier call returned.
pub fn landings() -> impl Stream<Item = ()> {
    let (wake, woken) = mpsc::unbounded();
    *WAKE.lock().expect("no wake panics while holding the lock") = Some(wake);
    woken
}

/// Runs `work` on a thread of its own that [`exit`] counts like a build thread.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn_kernel_work(work: impl FnOnce() + Send + 'static) {
    native::spawn_counted(Box::new(work));
}

/// Ends the process, without the teardown of the kernel's statics while a
/// build thread, such as a stopped one, still runs in the kernel.
#[cfg(not(target_arch = "wasm32"))]
pub fn exit() {
    #[cfg(unix)]
    if native::LIVE.load(std::sync::atomic::Ordering::SeqCst) > 0 {
        use std::io::Write;
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        // SAFETY: the app wrote everything it keeps before its event loop returned.
        unsafe { libc::_exit(0) }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::Threads;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::wake;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The threads running kernel work.
    pub static LIVE: AtomicUsize = AtomicUsize::new(0);

    #[derive(Debug)]
    pub struct Threads;

    struct Live;

    impl Drop for Live {
        fn drop(&mut self) {
            LIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }

    fn spawn(work: Box<dyn FnOnce() + Send>) {
        spawn_counted(Box::new(move || {
            user_initiated();
            work();
        }));
    }

    pub fn spawn_counted(work: Box<dyn FnOnce() + Send>) {
        LIVE.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            let _live = Live;
            work();
        });
    }

    /// Gives the calling thread the priority of work the user waits for, which new threads lack on macOS.
    #[cfg_attr(not(target_os = "macos"), allow(clippy::missing_const_for_fn))]
    fn user_initiated() {
        #[cfg(target_os = "macos")]
        // SAFETY: the call only changes the class of the calling thread.
        unsafe {
            libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0);
        }
    }

    impl model_cache::Background for Threads {
        fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
            spawn(build);
        }

        fn landed(&self) {
            wake();
        }

        fn started(&self) {
            user_initiated();
        }

        fn first_away(&self) -> bool {
            true
        }
    }

    impl computegraph::Spawn for Threads {
        fn spawn(&self, work: Box<dyn FnOnce() + Send>) {
            spawn(Box::new(move || {
                work();
                wake();
            }));
        }
    }
}
