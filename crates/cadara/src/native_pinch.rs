//! Touchpad pinches on macOS. iced 0.14 drops the pinch events winit reports, so an `AppKit`
//! event monitor forwards their magnification, which the shell feeds to the viewport as the
//! ctrl + pixel scroll a browser sends for a pinch.

use iced::futures::channel::mpsc;
use objc2_app_kit::{NSEvent, NSEventMask};
use std::ptr::NonNull;
use std::sync::Mutex;

static PINCHES: Mutex<Option<mpsc::UnboundedReceiver<f32>>> = Mutex::new(None);

/// Starts forwarding pinches, once. Runs on the main thread.
pub fn install() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(install_monitor);
}

fn install_monitor() {
    let (sender, receiver) = mpsc::unbounded();
    *PINCHES.lock().expect("no holder of the pinch lock panics") = Some(receiver);
    let block = block2::RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit hands the monitor a live event that outlives the call.
        #[allow(clippy::cast_possible_truncation)]
        let magnification = unsafe { event.as_ref() }.magnification() as f32;
        let _ = sender.unbounded_send(magnification);
        event.as_ptr()
    });
    // SAFETY: the block returns the event it was given.
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::Magnify, &block)
    };
    // The monitor stays for the life of the app.
    std::mem::forget(monitor);
}

/// The magnification of every pinch, positive while the fingers spread.
pub fn subscription() -> iced::Subscription<f32> {
    iced::Subscription::run(|| {
        PINCHES
            .lock()
            .expect("no holder of the pinch lock panics")
            .take()
            .unwrap_or_else(|| mpsc::unbounded().1)
    })
}
