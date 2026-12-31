//! Lets winit's view answer what `VoiceOver` and other assistive tools ask on macOS.
//!
//! The view answers for the whole page: its children, the control with the focus and what lies
//! under a point. These three methods go onto winit's class once at runtime, like
//! `native_quit.rs` does with its delegate, and hand on to `AccessKit`, which keeps an
//! `NSAccessibilityElement` per control. `AccessKit`'s own way, a class of its own for the view,
//! needs a view nothing observes yet, while iced hands the window over once it is shown.
//!
//! All of it runs on the main thread, where iced updates the app and `AppKit` asks.

use accesskit::{ActionHandler, ActivationHandler, TreeUpdate};
use accesskit_macos::{NSArray, NSObject, NSPoint};
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::sel;
use std::cell::RefCell;
use std::ptr::null_mut;

/// The class of the view that fills a window of winit.
const VIEW: &std::ffi::CStr = c"WinitView";

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

/// The page behind the view.
struct Page {
    /// Made when an assistive tool first asks the view.
    adapter: Option<accesskit_macos::Adapter>,
    asked: Box<dyn ActivationHandler>,
    /// Goes to the adapter.
    acts: Option<Box<dyn ActionHandler>>,
    focused: bool,
}

struct Acts(Box<dyn ActionHandler>);

impl ActionHandler for Acts {
    fn do_action(&mut self, request: accesskit::ActionRequest) {
        self.0.do_action(request);
    }
}

/// The adapter of the view, with the calls of the one for Linux.
pub struct Adapter {
    answers: bool,
}

impl Adapter {
    /// Lets the view of the window answer from now on. `_left` is never told, as macOS doesn't say
    /// when the last assistive tool is gone.
    pub fn new(
        asked: impl ActivationHandler + 'static,
        acts: impl ActionHandler + 'static,
        _left: impl accesskit::DeactivationHandler + 'static,
    ) -> Self {
        PAGE.set(Some(Page {
            adapter: None,
            asked: Box::new(asked),
            acts: Some(Box::new(acts)),
            focused: false,
        }));
        let mut adapter = Self { answers: false };
        adapter.answer();
        adapter
    }

    /// Lets the view answer once winit has its class, which it makes with the first window.
    fn answer(&mut self) {
        if self.answers {
            return;
        }
        if let Some(class) = AnyClass::get(VIEW) {
            answer(class);
            self.answers = true;
        }
    }

    #[allow(clippy::unused_self, reason = "the same call as the adapter for Linux")]
    pub fn update_if_active(&self, page: impl FnOnce() -> TreeUpdate) {
        raise(|adapter| adapter.update_if_active(page));
    }

    pub fn update_window_focus_state(&mut self, focused: bool) {
        self.answer();
        with_page(|page| page.focused = focused);
        raise(|adapter| adapter.update_view_focus_state(focused));
    }
}

/// Runs `with` on the page, `None` once the app is gone or while the page is in use: AccessKit may
/// post a notification halfway, and a panic in the method a tool then asks would end the app.
fn with_page<R>(with: impl FnOnce(&mut Page) -> R) -> Option<R> {
    PAGE.with(|page| page.try_borrow_mut().ok()?.as_mut().map(with))
}

/// Runs `change` and posts the notifications it leads to, during which a tool may ask the view.
fn raise(
    change: impl FnOnce(&mut accesskit_macos::Adapter) -> Option<accesskit_macos::QueuedEvents>,
) {
    let events = with_page(|page| page.adapter.as_mut().and_then(change));
    if let Some(events) = events.flatten() {
        events.raise();
    }
}

/// What the page says for `view`, `None` as in [`with_page`].
fn ask<R>(
    view: &AnyObject,
    ask: impl FnOnce(&mut accesskit_macos::Adapter, &mut dyn ActivationHandler) -> R,
) -> Option<R> {
    with_page(|page| {
        if let Some(acts) = page.acts.take() {
            let view = std::ptr::from_ref(view).cast_mut().cast();
            // SAFETY: AppKit just called a method of this view on the main thread.
            let adapter = unsafe { accesskit_macos::Adapter::new(view, page.focused, Acts(acts)) };
            page.adapter = Some(adapter);
        }
        Some(ask(page.adapter.as_mut()?, &mut *page.asked))
    })
    .flatten()
}

extern "C-unwind" fn children(view: &AnyObject, _: Sel) -> *mut NSArray<NSObject> {
    ask(view, |adapter, asked| adapter.view_children(asked)).unwrap_or(null_mut())
}

extern "C-unwind" fn focus(view: &AnyObject, _: Sel) -> *mut NSObject {
    ask(view, |adapter, asked| adapter.focus(asked)).unwrap_or(null_mut())
}

extern "C-unwind" fn hit_test(view: &AnyObject, _: Sel, at: NSPoint) -> *mut NSObject {
    ask(view, |adapter, asked| adapter.hit_test(at, asked)).unwrap_or(null_mut())
}

/// Gives the views of `class` the methods an assistive tool asks.
fn answer(class: &AnyClass) {
    // SAFETY: each function takes the receiver, the selector and the arguments of its method and
    // returns what the method does, as the types say.
    let added = unsafe {
        let children = std::mem::transmute::<
            extern "C-unwind" fn(&AnyObject, Sel) -> *mut NSArray<NSObject>,
            Imp,
        >(children);
        let focus = std::mem::transmute::<
            extern "C-unwind" fn(&AnyObject, Sel) -> *mut NSObject,
            Imp,
        >(focus);
        let hit_test = std::mem::transmute::<
            extern "C-unwind" fn(&AnyObject, Sel, NSPoint) -> *mut NSObject,
            Imp,
        >(hit_test);
        let class = std::ptr::from_ref(class).cast_mut();
        [
            (sel!(accessibilityChildren), children, c"@@:"),
            (sel!(accessibilityFocusedUIElement), focus, c"@@:"),
            (sel!(accessibilityHitTest:), hit_test, c"@@:{CGPoint=dd}"),
        ]
        .map(|(name, call, types)| objc2::ffi::class_addMethod(class, name, call, types.as_ptr()))
    };
    if added.iter().any(|added| !added.as_bool()) {
        log::error!("winit's view answers assistive tools already, so they may miss the page");
    }
}

/// The page as an assistive tool finds it from the window, for the debug driver and the tests.
#[cfg(debug_driver)]
pub mod found {
    use super::VIEW;
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder};
    use objc2::{class, msg_send};
    use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};

    /// One element below the view.
    struct Element {
        depth: usize,
        object: Retained<AnyObject>,
    }

    /// What an element answers.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Said {
        /// How many elements it is in.
        pub depth: usize,
        pub role: String,
        pub title: String,
        pub value: String,
        pub help: String,
        pub enabled: bool,
        /// The view finds it under its middle.
        pub hit: bool,
        /// Where it is in the view, in points from its top left corner.
        pub place: iced::Rectangle,
    }

    /// The view of the window of the app.
    fn view() -> Option<Retained<AnyObject>> {
        let class = AnyClass::get(VIEW)?;
        // SAFETY: documented `NSApplication`, `NSWindow` and `NSObject` methods, on the main thread.
        unsafe {
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let windows: Retained<NSArray> = msg_send![&app, windows];
            windows.iter().find_map(|window| {
                let view: Option<Retained<AnyObject>> = msg_send![&window, contentView];
                view.filter(|view| msg_send![&**view, isKindOfClass: class])
            })
        }
    }

    /// Pixels of the screen per point of the window of the app.
    pub fn backing() -> Option<f64> {
        // SAFETY: documented `NSView` and `NSWindow` methods, on the main thread.
        unsafe {
            let window: Retained<AnyObject> = msg_send![&view()?, window];
            Some(msg_send![&window, backingScaleFactor])
        }
    }

    /// Where `frame`, a rectangle of the screen, is in the view, from its top left corner.
    #[allow(clippy::cast_possible_truncation, reason = "a window is far smaller")]
    fn place(frame: NSRect) -> iced::Rectangle {
        let Some(view) = view() else {
            return iced::Rectangle::default();
        };
        // SAFETY: documented `NSView` and `NSWindow` methods, on the main thread. The view fills its
        // window from the bottom left corner, where the window counts from.
        let (inside, view): (NSRect, NSRect) = unsafe {
            let window: Retained<AnyObject> = msg_send![&view, window];
            (
                msg_send![&window, convertRectFromScreen: frame],
                msg_send![&view, frame],
            )
        };
        iced::Rectangle {
            x: inside.origin.x as f32,
            y: (view.size.height - inside.origin.y - inside.size.height) as f32,
            width: inside.size.width as f32,
            height: inside.size.height as f32,
        }
    }

    /// Makes a window of `size` that never shows, with a view that stands in for winit's, for a
    /// test without a running app.
    ///
    /// # Panics
    /// Panics when winit made its own view, or a second time.
    pub fn stand_in(size: iced::Size) {
        let class = ClassBuilder::new(VIEW, class!(NSView))
            .expect("no window of winit is in a test")
            .register();
        let frame = NSRect::new(
            NSPoint::ZERO,
            NSSize::new(size.width.into(), size.height.into()),
        );
        // `NSBackingStoreBuffered`, and no title bar around the view.
        let (style, backing) = (0_usize, 2_usize);
        // SAFETY: the documented initializers of `NSWindow` and `NSView`, on the main thread. The
        // window stays for the rest of the test, so nothing releases it.
        unsafe {
            let _: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let window: Allocated<AnyObject> = msg_send![class!(NSWindow), alloc];
            let window: Retained<AnyObject> = msg_send![
                window, initWithContentRect: frame, styleMask: style, backing: backing, defer: false
            ];
            let view: Allocated<AnyObject> = msg_send![class, alloc];
            let view: Retained<AnyObject> = msg_send![view, initWithFrame: frame];
            let () = msg_send![&window, setContentView: &*view];
            std::mem::forget(window);
        }
    }

    /// Every element below the view, in the order a tool reads them.
    fn elements() -> Vec<Element> {
        let mut found = Vec::new();
        let mut open: Vec<_> = view().into_iter().map(|view| (view, 0)).collect();
        while let Some((object, depth)) = open.pop() {
            // SAFETY: the method of `NSAccessibility` every element and view has.
            let below: Option<Retained<NSArray>> =
                unsafe { msg_send![&object, accessibilityChildren] };
            let below = below.map_or_default(|below| below.to_vec());
            open.extend(below.into_iter().rev().map(|child| (child, depth + 1)));
            if depth > 0 {
                found.push(Element { depth, object });
            }
        }
        found
    }

    /// What every element below the view answers, in the order a tool reads them.
    pub fn said() -> Vec<Said> {
        elements().iter().map(Element::said).collect()
    }

    /// What the element with the focus answers, as the view names it.
    pub fn focused() -> Option<Said> {
        // SAFETY: the method of `NSAccessibility` every view has.
        let object: Option<Retained<AnyObject>> =
            unsafe { msg_send![&view()?, accessibilityFocusedUIElement] };
        object.map(|object| Element { depth: 0, object }.said())
    }

    /// The text of what a method answered.
    fn text(answer: Option<Retained<AnyObject>>) -> String {
        answer.map_or_else(String::new, |answer| {
            // SAFETY: every object has a `description`.
            let text: Retained<NSString> = unsafe { msg_send![&answer, description] };
            text.to_string()
        })
    }

    impl Element {
        fn said(&self) -> Said {
            let object = &self.object;
            // SAFETY: methods of `NSAccessibility` that return an object or nothing, a flag and a
            // rectangle, as the types say.
            unsafe {
                let frame: NSRect = msg_send![object, accessibilityFrame];
                Said {
                    depth: self.depth,
                    role: text(msg_send![object, accessibilityRole]),
                    title: text(msg_send![object, accessibilityTitle]),
                    value: text(msg_send![object, accessibilityValue]),
                    help: text(msg_send![object, accessibilityHelp]),
                    enabled: msg_send![object, isAccessibilityEnabled],
                    hit: self.lies_under_middle_of(frame),
                    place: place(frame),
                }
            }
        }

        fn lies_under_middle_of(&self, frame: NSRect) -> bool {
            let middle = NSPoint::new(
                frame.origin.x + frame.size.width / 2.0,
                frame.origin.y + frame.size.height / 2.0,
            );
            // SAFETY: the method of `NSAccessibility` that takes a point of the screen.
            let hit: Option<Retained<AnyObject>> =
                view().and_then(|view| unsafe { msg_send![&view, accessibilityHitTest: middle] });
            hit.is_some_and(|hit| Retained::as_ptr(&hit) == Retained::as_ptr(&self.object))
        }
    }

    /// Logs every element with what it answers.
    pub fn log() {
        for said in said() {
            log::error!("debug dump reader: {said:?}");
        }
        log::error!("debug dump reader focus: {:?}", focused());
    }

    /// Presses the first element titled `title` as a tool does, or without `press` gives it the
    /// focus, `false` when there is none or it takes no press.
    pub fn act(title: &str, press: bool) -> bool {
        let elements = elements();
        let Some(element) = elements.iter().find(|one| one.said().title == title) else {
            return false;
        };
        // SAFETY: methods of `NSAccessibility` that take nothing and a flag.
        unsafe {
            if press {
                msg_send![&element.object, accessibilityPerformPress]
            } else {
                let () = msg_send![&element.object, setAccessibilityFocused: true];
                true
            }
        }
    }
}
