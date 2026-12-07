//! Quitting on macOS. Quit in the app menu, Cmd+Q and the Dock end the app through
//! `terminate:`, which exits before the app writes what it holds, so the app delegate cancels
//! it and the app closes its window the way the close button does. A logout, restart or
//! shutdown still quits at once, since a cancel would stop it.

use iced::futures::channel::mpsc;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{msg_send, sel};
use std::sync::{Mutex, OnceLock};

static SENDER: OnceLock<mpsc::UnboundedSender<()>> = OnceLock::new();
static QUITS: Mutex<Option<mpsc::UnboundedReceiver<()>>> = Mutex::new(None);

const TERMINATE_CANCEL: usize = 0;
const TERMINATE_NOW: usize = 1;
/// `kAEQuitReason`, which only the system's quit for a logout, restart or shutdown carries.
const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");

/// Routes quitting through the app, once. Runs on the main thread after winit made its event loop.
pub fn install() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(add_should_terminate);
}

extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: *mut AnyObject) -> usize {
    if system_quit() {
        log::warn!("quitting at once for a logout, restart or shutdown");
        return TERMINATE_NOW;
    }
    if let Some(sender) = SENDER.get() {
        let _ = sender.unbounded_send(());
    }
    TERMINATE_CANCEL
}

fn system_quit() -> bool {
    let Some(manager) = AnyClass::get(c"NSAppleEventManager") else {
        return false;
    };
    // SAFETY: these are the documented `NSAppleEventManager` and `NSAppleEventDescriptor`
    // methods with their argument and return types.
    unsafe {
        let manager: Retained<AnyObject> = msg_send![manager, sharedAppleEventManager];
        let event: Option<Retained<AnyObject>> = msg_send![&manager, currentAppleEvent];
        event.is_some_and(|event| {
            let reason: Option<Retained<AnyObject>> =
                msg_send![&event, attributeDescriptorForKeyword: QUIT_REASON];
            reason.is_some()
        })
    }
}

fn add_should_terminate() {
    let Some(delegate) = AnyClass::get(c"WinitApplicationDelegate") else {
        log::error!("winit's app delegate is missing, so quitting skips saving");
        return;
    };
    let (sender, receiver) = mpsc::unbounded();
    let _ = SENDER.set(sender);
    *QUITS.lock().expect("no holder of the quit lock panics") = Some(receiver);
    // SAFETY: the function takes the receiver, selector and sender of
    // `applicationShouldTerminate:` and returns its `NSUInteger` reply, as the types say.
    let added = unsafe {
        let imp = std::mem::transmute::<
            extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize,
            Imp,
        >(should_terminate);
        objc2::ffi::class_addMethod(
            std::ptr::from_ref(delegate).cast_mut(),
            sel!(applicationShouldTerminate:),
            imp,
            c"Q@:@".as_ptr(),
        )
    };
    if !added.as_bool() {
        log::error!("winit's app delegate answers quitting already, so quitting skips saving");
    }
}

/// Fires once per quit the app should carry out.
pub fn subscription() -> iced::Subscription<()> {
    iced::Subscription::run(|| {
        QUITS
            .lock()
            .expect("no holder of the quit lock panics")
            .take()
            .unwrap_or_else(|| mpsc::unbounded().1)
    })
}
