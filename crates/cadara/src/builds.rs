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
    return Arc::new(ModelCache::in_background(Arc::new(native::Threads)));
    #[cfg(target_arch = "wasm32")]
    crate::worker::model_cache().unwrap_or_else(|| Arc::new(ModelCache::new()))
}

/// Runs the background outputs of a viewport.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawner() -> Arc<dyn computegraph::Spawn> {
    Arc::new(native::Threads)
}

/// Wakes the app whenever a build or background output lands, which redraws what showed a stand-in.
pub fn subscription() -> iced::Subscription<Message> {
    iced::Subscription::run(landings)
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

fn landings() -> impl Stream<Item = Message> {
    let (wake, woken) = mpsc::unbounded();
    *WAKE.lock().expect("no wake panics while holding the lock") = Some(wake);
    woken.map(|()| Message::ModelLanded)
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::wake;
    use modeling_module::persistent_data::BuiltModel;

    #[derive(Debug)]
    pub struct Threads;

    fn spawn(work: Box<dyn FnOnce() + Send>) {
        std::thread::spawn(move || {
            // Gives the work the priority of work the user waits for, which new threads lack on macOS.
            #[cfg(target_os = "macos")]
            // SAFETY: the call only changes the class of the calling thread.
            unsafe {
                libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INITIATED, 0);
            }
            work();
        });
    }

    impl model_cache::Background for Threads {
        fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
            spawn(build);
        }

        fn prepare(&self, model: &BuiltModel) {
            modeling_workspace::viewport::rich_mesh::triangulate(model);
        }

        fn landed(&self) {
            wake();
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
