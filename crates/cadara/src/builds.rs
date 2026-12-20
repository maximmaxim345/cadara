//! Builds models and computes background outputs of the viewport away from
//! the drawing thread (natively on threads, on the web in a Web Worker), and
//! wakes the app when one lands.

use crate::Message;
use iced::futures::{Stream, StreamExt};
use model_cache::ModelCache;
use std::sync::Arc;
use workspace_kit::background::landings;
#[cfg(not(target_arch = "wasm32"))]
use workspace_kit::background::Threads;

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

/// Wakes the app whenever a build or background output lands, which redraws what showed a stand-in.
pub fn subscription() -> iced::Subscription<Message> {
    iced::Subscription::run(landing_messages)
}

fn landing_messages() -> impl Stream<Item = Message> {
    landings().map(|()| Message::ModelLanded)
}
