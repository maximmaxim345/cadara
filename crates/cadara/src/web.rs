//! The browser around the canvas: the canvas covers the visible part of the
//! page, so the layout follows the window and the on-screen keyboard, and a
//! hidden input opens the system keyboard for text fields.

use crate::Message;
use icara::system_keyboard::{is_for_app, Edit, Keyboard};
use iced::futures::StreamExt;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::JsCast;

thread_local! {
    static ARROWS: Cell<bool> = const { Cell::new(false) };
    /// The page knows that the app draws.
    static READY: Cell<bool> = const { Cell::new(false) };
    static WAKE: RefCell<Option<iced::futures::channel::mpsc::UnboundedSender<()>>> =
        const { RefCell::new(None) };
    static HIDE: RefCell<Option<iced::futures::channel::mpsc::UnboundedSender<()>>> =
        const { RefCell::new(None) };
    static QUESTION: RefCell<Option<iced::futures::channel::mpsc::UnboundedSender<()>>> =
        const { RefCell::new(None) };
}

const SAFE_AREA_PROBE: &str = "cadara-safe-area";
/// The attribute of the page's root that `index.html` reads when the app stopped.
const SAVING_FAILS: &str = "data-saving-fails";
/// Minimum drop in visible height attributed to the keyboard.
const KEYBOARD: f64 = 120.0;

/// Listens to the browser's resizes and installs the system keyboard.
pub fn install() {
    let Some(window) = web_sys::window() else {
        return;
    };
    leave_shortcuts_to_the_browser(&window);
    canvas_clipboard(&window);
    add_safe_area_probe(&window);
    listen(&window, "resize", |_| fit_canvas());
    if let Some(viewport) = window.visual_viewport() {
        listen(&viewport, "resize", |_| fit_canvas());
        listen(&viewport, "scroll", |_| fit_canvas());
    }
    if let Some(keyboard) = WebKeyboard::new() {
        icara::system_keyboard::install(keyboard);
    }
    listen(&window, "pagehide", |_| send(&HIDE));
    listen(&window, "cadara-question", |_| send(&QUESTION));
    if let Some(document) = window.document() {
        if let Some(status) = document.get_element_by_id("loading-blocked") {
            status.set_text_content(Some(crate::home::words::projects_storage_blocked()));
        }
        // Also when it shows again, so the tab knows the drafts other tabs kept meanwhile.
        listen(&document, "visibilitychange", |_| send(&HIDE));
    }
}

/// Has the browser ask before it leaves the page while `ask`, since an export ends with the page.
/// Only then, as some browsers keep no page for Back that listens to this.
pub fn ask_before_leaving(ask: bool) {
    thread_local! {
        static ASKS: Cell<bool> = const { Cell::new(false) };
        static LEAVING: Closure<dyn FnMut(web_sys::Event)> =
            Closure::new(|event: web_sys::Event| event.prevent_default());
    }
    if ASKS.replace(ask) == ask {
        return;
    }
    if let Some(window) = web_sys::window() {
        LEAVING.with(|leaving| {
            window.set_onbeforeunload(ask.then(|| leaving.as_ref().unchecked_ref()));
        });
    }
}

/// Only the hosted editor has these links.
pub fn notice_link(id: &str) -> Option<web_sys::HtmlAnchorElement> {
    web_sys::window()?
        .document()?
        .get_element_by_id(id)?
        .dyn_into()
        .ok()
}

/// Puts `text` on the clipboard, which iced's own can't. Whether the browser did.
#[allow(clippy::future_not_send)]
pub async fn copy(text: String) -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let clipboard = window.navigator().clipboard();
    // A page without a secure address has none.
    if clipboard.is_undefined() {
        return false;
    }
    let written = wasm_bindgen_futures::JsFuture::from(clipboard.write_text(&text)).await;
    written.is_ok()
}

/// Wakes the app after the system keyboard edited a field, so the field takes the edit.
pub fn keyboard_edits() -> iced::Subscription<Message> {
    iced::Subscription::run(|| {
        let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
        WAKE.with(|wake| *wake.borrow_mut() = Some(sender));
        receiver.map(|()| Message::KeyboardEdited)
    })
}

/// Tells the app when the page hides, shows or goes away, so it writes what waits to be saved.
pub fn hides() -> iced::Subscription<Message> {
    iced::Subscription::run(|| {
        let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
        HIDE.with(|hide| *hide.borrow_mut() = Some(sender));
        receiver.map(|()| Message::PageHidden)
    })
}

/// Tells the app when the page asks whether it still runs, which it does after an error.
pub fn questions() -> iced::Subscription<Message> {
    iced::Subscription::run(|| {
        let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
        QUESTION.with(|question| *question.borrow_mut() = Some(sender));
        receiver.map(|()| Message::PageAsked)
    })
}

/// Answers the page's question whether the app still runs, without which the page says it stopped.
pub fn answer() {
    if let (Some(window), Ok(answer)) = (web_sys::window(), web_sys::Event::new("cadara-answer")) {
        let _ = window.dispatch_event(&answer);
    }
}

/// Whether the address asks for the lamp of the example project, with `?open=lamp`. It asks once:
/// the address loses its query, so a reload doesn't bring a deleted example back.
pub fn asks_for_lamp() -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let location = window.location();
    let asked = location.search().is_ok_and(|query| {
        query
            .trim_start_matches('?')
            .split('&')
            .any(|q| q == "open=lamp")
    });
    if asked {
        if let (Ok(history), Ok(path)) = (window.history(), location.pathname()) {
            let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&path));
        }
    }
    asked
}

/// Marks the page while saving `fails`, so its notice that the app stopped doesn't call the work saved.
pub fn tell_saving(fails: bool) {
    let page = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element());
    if let Some(page) = page {
        let _ = page.toggle_attribute_with_force(SAVING_FAILS, fails);
    }
}

/// Tells the app of the frames it draws until [`ready`] told the page of one.
pub fn first_frame() -> iced::Subscription<Message> {
    if READY.get() {
        iced::Subscription::none()
    } else {
        iced::window::frames().map(|_| Message::FrameDrawn)
    }
}

/// Tells the page once that a frame of the app is on screen, and where the mark in its header
/// lies, onto which the loading page moves its own.
pub fn ready() -> iced::Task<Message> {
    if READY.replace(true) {
        return iced::Task::none();
    }
    iced::advanced::widget::operate(crate::home::FindMark::default())
        .map(|mark| {
            let tell = move || {
                let _ = dispatch_ready(mark);
            };
            // What the app drew is on screen by the next frame of the page.
            let next = Closure::once_into_js(tell);
            let waits = web_sys::window()
                .is_some_and(|w| w.request_animation_frame(next.unchecked_ref()).is_ok());
            if !waits {
                tell();
            }
        })
        .discard()
}

/// Dispatches `cadara-ready` on the window. Its `detail` holds the `x`, `y`, `width` and `height`
/// of `mark` in CSS pixels from the top left of the page, or is null without one.
fn dispatch_ready(mark: Option<iced::Rectangle>) -> Option<()> {
    let detail = mark
        .and_then(on_page)
        .unwrap_or(wasm_bindgen::JsValue::NULL);
    let init = web_sys::CustomEventInit::new();
    init.set_detail(&detail);
    let event = web_sys::CustomEvent::new_with_event_init_dict("cadara-ready", &init).ok()?;
    web_sys::window()?.dispatch_event(&event).ok()?;
    Some(())
}

thread_local! {
    /// CSS pixels per pixel the app lays out in, which grows with the size of the interface.
    static INTERFACE: Cell<f32> = const { Cell::new(1.0) };
}

pub fn set_interface_scale(scale: f32) {
    INTERFACE.set(scale);
}

/// The rectangle `bounds` of the canvas as an object in the coordinates of the page.
fn on_page(bounds: iced::Rectangle) -> Option<wasm_bindgen::JsValue> {
    let canvas = canvas()?.get_bounding_client_rect();
    let bounds = bounds * INTERFACE.get();
    let rectangle = js_sys::Object::new();
    for (name, value) in [
        ("x", canvas.left() + f64::from(bounds.x)),
        ("y", canvas.top() + f64::from(bounds.y)),
        ("width", f64::from(bounds.width)),
        ("height", f64::from(bounds.height)),
    ] {
        js_sys::Reflect::set(&rectangle, &name.into(), &value.into()).ok()?;
    }
    Some(rectangle.into())
}

fn wake() {
    send(&WAKE);
}

fn send(
    to: &'static std::thread::LocalKey<
        RefCell<Option<iced::futures::channel::mpsc::UnboundedSender<()>>>,
    >,
) {
    to.with(|sender| {
        if let Some(sender) = &*sender.borrow() {
            let _ = sender.unbounded_send(());
        }
    });
}

fn listen(
    target: &web_sys::EventTarget,
    kind: &str,
    mut handler: impl FnMut(web_sys::Event) + 'static,
) {
    let closure = Closure::<dyn FnMut(web_sys::Event)>::new(move |event| handler(event));
    let _ = target.add_event_listener_with_callback(kind, closure.as_ref().unchecked_ref());
    closure.forget();
}

/// Whether the browser zooms the page at this key. The app has no shortcut on any of them.
///
/// The key of the 0 types another character without Shift on some keyboards, like `à` on a French one.
fn is_page_zoom(event: &web_sys::KeyboardEvent) -> bool {
    let command = event.ctrl_key() || event.meta_key();
    let key = event.key();
    command
        && !event.alt_key()
        && (matches!(key.as_str(), "+" | "=" | "-" | "_" | "0") || event.code() == "Digit0")
}

/// Stop these keys before winit cancels the browser's zoom or clipboard event.
fn leave_shortcuts_to_the_browser(window: &web_sys::Window) {
    let before =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(|event: web_sys::KeyboardEvent| {
            let clipboard = (event.ctrl_key() || event.meta_key())
                && !event.alt_key()
                && (matches!(event.key().to_ascii_lowercase().as_str(), "c" | "x" | "v")
                    || matches!(event.code().as_str(), "KeyC" | "KeyX" | "KeyV"))
                && icara::canvas_clipboard::active();
            if is_page_zoom(&event) || clipboard {
                event.stop_propagation();
            }
        });
    let _ = window.add_event_listener_with_callback_and_bool(
        "keydown",
        before.as_ref().unchecked_ref(),
        true,
    );
    before.forget();
}

/// The DOM input handles touch edits itself. A field focused on the canvas
/// needs the clipboard data during the event, before the next iced update.
fn canvas_clipboard(window: &web_sys::Window) {
    use icara::canvas_clipboard as clipboard;
    clipboard::install();
    for kind in ["copy", "cut", "paste"] {
        listen(window, kind, move |event| {
            let Some(event) = event.dyn_ref::<web_sys::ClipboardEvent>() else {
                return;
            };
            let Some(target) = event
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            else {
                return;
            };
            if !matches!(target.tag_name().as_str(), "CANVAS" | "BODY")
                || !clipboard::active()
                || !event.cancelable()
                || event.default_prevented()
            {
                return;
            }
            let Some(data) = event.clipboard_data() else {
                return;
            };
            let handled = if kind == "paste" {
                data.get_data("text/plain").is_ok_and(clipboard::paste)
            } else {
                clipboard::copy(kind == "cut", |text| {
                    data.set_data("text/plain", text).is_ok()
                })
            };
            if handled {
                event.prevent_default();
                wake();
            }
        });
    }
}

/// The canvas of the app, which iced puts straight into the body. The loading page has one of its own
/// further down.
fn canvas() -> Option<web_sys::Element> {
    web_sys::window()?
        .document()?
        .query_selector("body > canvas")
        .ok()
        .flatten()
}

/// Sizes the canvas to the part of the page the user sees, which shrinks
/// while the on-screen keyboard is open.
pub fn fit_canvas() {
    let (Some(window), Some(canvas)) = (web_sys::window(), canvas()) else {
        return;
    };
    let size = |value: Result<wasm_bindgen::JsValue, _>| {
        value.ok().and_then(|v| v.as_f64()).unwrap_or_default()
    };
    let (left, top, width, height) = match window.visual_viewport() {
        Some(viewport) if (viewport.scale() - 1.0).abs() < 0.01 => (
            viewport.offset_left(),
            viewport.offset_top(),
            viewport.width(),
            viewport.height(),
        ),
        _ => (
            0.0,
            0.0,
            size(window.inner_width()),
            size(window.inner_height()),
        ),
    };
    if !window
        .document()
        .and_then(|document| document.active_element())
        .is_some_and(|element| matches!(element.tag_name().as_str(), "INPUT" | "TEXTAREA"))
    {
        BEFORE_FOCUS.set(None);
    }
    // The page takes no finger gestures of its own, so fingers reach the app.
    let _ = canvas.set_attribute(
        "style",
        &format!(
            "display: block; position: fixed; left: {left}px; top: {top}px; \
             width: {width}px; height: {height}px; touch-action: none"
        ),
    );
}

/// Adds an invisible element padded by the safe area insets, which [`safe_area`] reads.
fn add_safe_area_probe(window: &web_sys::Window) -> Option<()> {
    let document = window.document()?;
    let probe = document.create_element("div").ok()?;
    probe.set_id(SAFE_AREA_PROBE);
    probe
        .set_attribute(
            "style",
            "position: fixed; visibility: hidden; pointer-events: none; \
             padding: env(safe-area-inset-top) env(safe-area-inset-right) \
             env(safe-area-inset-bottom) env(safe-area-inset-left)",
        )
        .ok()?;
    document.body()?.append_child(&probe).ok()?;
    Some(())
}

/// The edges of the page the notch, rounded corners and home indicator cover, in CSS pixels.
pub fn safe_area() -> iced::Padding {
    let read = || {
        let window = web_sys::window()?;
        let probe = window.document()?.get_element_by_id(SAFE_AREA_PROBE)?;
        let style = window.get_computed_style(&probe).ok()??;
        let inset = |side: &str| {
            style
                .get_property_value(&format!("padding-{side}"))
                .ok()
                .and_then(|value| value.trim_end_matches("px").parse::<f32>().ok())
                .unwrap_or_default()
        };
        // The on-screen keyboard covers the home indicator, which keeps its inset.
        let keyboard = keyboard_visible(&window);
        Some(iced::Padding {
            top: inset("top"),
            right: inset("right"),
            bottom: if keyboard { 0.0 } else { inset("bottom") },
            left: inset("left"),
        })
    };
    read().unwrap_or(iced::Padding::ZERO)
}

// Browsers with `resizes-content` shrink the window itself. Remember its size
// before focus so a keyboard resize can be distinguished from a rotation.
thread_local! {
    static BEFORE_FOCUS: Cell<Option<(f64, f64)>> = const { Cell::new(None) };
}

fn window_size(window: &web_sys::Window) -> Option<(f64, f64)> {
    Some((
        window.inner_width().ok()?.as_f64()?,
        window.inner_height().ok()?.as_f64()?,
    ))
}

fn full_height(window: &web_sys::Window) -> Option<f64> {
    let (width, height) = window_size(window)?;
    if let Some((before, high)) = BEFORE_FOCUS.get() {
        if (width - before).abs() < 1.0 {
            return Some(high.max(height));
        }
        BEFORE_FOCUS.set(None);
    }
    Some(height)
}

/// Height used to choose the page layout, in CSS pixels like `visible`. The canvas still fits the visible viewport.
#[allow(clippy::cast_possible_truncation)]
pub fn layout_height(visible: f32) -> f32 {
    web_sys::window()
        .filter(keyboard_visible)
        .and_then(|window| full_height(&window))
        .map_or(visible, |height| height as f32)
}

fn keyboard_visible(window: &web_sys::Window) -> bool {
    window.visual_viewport().is_some_and(|viewport| {
        full_height(window)
            .is_some_and(|height| viewport.height() * viewport.scale() < height - KEYBOARD)
    })
}

fn utf16_offset(value: &str, byte: usize) -> u32 {
    let units = value[..byte.min(value.len())].encode_utf16().count();
    u32::try_from(units).unwrap_or(u32::MAX)
}

fn byte_offset(value: &str, utf16: u32) -> usize {
    let mut units = 0;
    for (byte, c) in value.char_indices() {
        if units >= utf16 as usize {
            return byte;
        }
        units += c.len_utf16();
    }
    value.len()
}

const INPUT_STYLE: &str = "position: fixed; opacity: 0; pointer-events: none; \
    font-size: 16px; border: 0; padding: 0; margin: 0; background: transparent; \
    color: transparent; caret-color: transparent";

/// Passes Up and Down on to the app too, which move the tool search's highlight.
pub fn forward_arrows(on: bool) {
    ARROWS.set(on);
}

#[derive(Default)]
struct Shared {
    edit: RefCell<Option<Edit>>,
    /// A field has focus and wants the keyboard.
    wanted: Cell<bool>,
    /// A finger is down on a field, which takes the keyboard if it lifts in place.
    prepared: Cell<bool>,
    /// The app focuses a field for the finger lifting now.
    expected: Cell<bool>,
    /// Where the field the input stands in for lies, in the canvas's coordinates.
    field: Cell<Option<iced::Rectangle>>,
    /// The app blurs the input itself, so the blur dismisses nothing.
    hiding: Cell<bool>,
    /// A field showed the keyboard since the last [`Shared::settle`].
    shown: Cell<bool>,
    /// A field gave up the keyboard since the last [`Shared::settle`].
    hidden: Cell<bool>,
    /// A [`Shared::settle`] waits to run.
    settling: Cell<bool>,
    /// The text and selection the field holds, as far as the input knows.
    known: RefCell<(String, Range<usize>)>,
}

impl Shared {
    /// Hands the input's text and selection to the field that wants the keyboard, when the
    /// user `typed` or they changed.
    fn read(&self, input: &web_sys::HtmlInputElement, typed: bool) {
        if !self.wanted.get() {
            return;
        }
        let value = input.value();
        let at = |offset: Option<u32>| offset.map_or(value.len(), |o| byte_offset(&value, o));
        let start = at(input.selection_start().ok().flatten());
        let end = at(input.selection_end().ok().flatten());
        let read = (value, start..end);
        if !typed && *self.known.borrow() == read {
            return;
        }
        let typed = typed || matches!(*self.edit.borrow(), Some(Edit::Text { typed: true, .. }));
        *self.known.borrow_mut() = read.clone();
        *self.edit.borrow_mut() = Some(Edit::Text {
            value: read.0,
            selection: read.1,
            typed,
        });
        wake();
    }

    /// Runs [`Self::settle`] once the app finished handling the current event.
    fn settle_later(self: &Rc<Self>, input: &web_sys::HtmlInputElement) {
        if self.settling.replace(true) {
            return;
        }
        let (shared, input) = (self.clone(), input.clone());
        let settle = Closure::once_into_js(move || shared.settle(&input));
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback(settle.unchecked_ref());
        }
    }

    fn on_blur(&self, input: &web_sys::HtmlInputElement, event: &web_sys::Event) {
        // A press on the canvas focuses it, and the app decides what that tap does.
        let to_canvas = event
            .dyn_ref::<web_sys::FocusEvent>()
            .and_then(web_sys::FocusEvent::related_target)
            .zip(canvas())
            .is_some_and(|(target, canvas)| {
                target
                    .dyn_ref::<web_sys::Node>()
                    .is_some_and(|n| n.is_same_node(Some(&canvas)))
            });
        if !self.hiding.get() && !to_canvas && self.wanted.replace(false) {
            self.clear_password(input);
            *self.edit.borrow_mut() = Some(Edit::Dismissed);
            wake();
        }
    }

    fn clear_password(&self, input: &web_sys::HtmlInputElement) {
        if input.type_() == "password" {
            input.set_value("");
            let _ = input.set_selection_range(0, 0);
            *self.known.borrow_mut() = (String::new(), 0..0);
            self.edit.borrow_mut().take();
        }
    }

    /// Hides the keyboard a field gave up unless another field took it in the same event, so
    /// moving between fields keeps it open.
    fn settle(&self, input: &web_sys::HtmlInputElement) {
        self.settling.set(false);
        let shown = self.shown.replace(false);
        if self.hidden.replace(false) && !shown {
            self.edit.borrow_mut().take();
            self.clear_password(input);
            self.wanted.set(false);
            self.prepared.set(false);
            self.field.set(None);
            if is_focused(input) {
                self.blur(input);
                // A tap outside leaves the next key to the app.
                if let Some(canvas) =
                    canvas().and_then(|c| c.dyn_into::<web_sys::HtmlElement>().ok())
                {
                    let _ = canvas.focus();
                }
            }
        }
    }

    /// Blurs `input` without dismissing the keyboard.
    fn blur(&self, input: &web_sys::HtmlInputElement) {
        self.hiding.set(true);
        let _ = input.blur();
        self.hiding.set(false);
    }
}

/// A transparent `<input>` the browser opens its keyboard for.
struct WebKeyboard {
    input: web_sys::HtmlInputElement,
    shared: Rc<Shared>,
    /// The same around a `<textarea>`, for fields of several lines.
    lines: Option<Box<Self>>,
}

impl WebKeyboard {
    fn new() -> Option<Self> {
        let lines = Self::around("textarea")?;
        let keyboard = Self::around("input")?;
        keep_keyboard_focus(
            &web_sys::window()?.document()?,
            keyboard.input.clone(),
            lines.input.clone(),
        );
        Some(Self {
            lines: Some(Box::new(lines)),
            ..keyboard
        })
    }

    /// The keyboard for a hidden `<input>` or `<textarea>`.
    fn around(element: &str) -> Option<Self> {
        let document = web_sys::window()?.document()?;
        let several_lines = element == "textarea";
        // A `<textarea>` has every member of an `<input>` used here.
        let input: web_sys::HtmlInputElement =
            document.create_element(element).ok()?.unchecked_into();
        for (name, value) in [
            ("style", INPUT_STYLE),
            ("inputmode", "text"),
            ("enterkeyhint", if several_lines { "enter" } else { "done" }),
            ("autocomplete", "off"),
            ("aria-hidden", "true"),
        ] {
            input.set_attribute(name, value).ok()?;
        }
        document.body()?.append_child(&input).ok()?;
        listen(&input, "focus", |_| {
            if let Some(window) = web_sys::window() {
                // A tap on another field can transfer focus with the keyboard still up.
                if !keyboard_visible(&window) {
                    BEFORE_FOCUS.set(window_size(&window));
                }
            }
        });
        let shared = Rc::new(Shared::default());
        {
            let (input_ref, shared) = (input.clone(), shared.clone());
            listen(&input, "input", move |_| shared.read(&input_ref, true));
        }
        {
            // Caret moves from a hardware keyboard change no text.
            let (input_ref, shared) = (input.clone(), shared.clone());
            listen(&document, "selectionchange", move |_| {
                if is_focused(&input_ref) {
                    shared.read(&input_ref, false);
                }
            });
        }
        for kind in ["keydown", "keyup"] {
            listen(&input, kind, move |event| {
                let Some(event) = event.dyn_ref::<web_sys::KeyboardEvent>() else {
                    return;
                };
                // An input method confirms its candidate with Enter.
                let key = event.key();
                let command = event.ctrl_key() || event.meta_key();
                if event.is_composing() || !is_for_app(&key, command, several_lines, ARROWS.get()) {
                    return;
                }
                if !matches!(key.as_str(), "Shift" | "Control" | "Meta") {
                    event.prevent_default();
                }
                let init = web_sys::KeyboardEventInit::new();
                init.set_key(&event.key());
                init.set_code(&event.code());
                init.set_shift_key(event.shift_key());
                init.set_ctrl_key(event.ctrl_key());
                init.set_meta_key(event.meta_key());
                init.set_bubbles(true);
                init.set_cancelable(true);
                let forwarded = web_sys::KeyboardEvent::new_with_keyboard_event_init_dict(
                    &event.type_(),
                    &init,
                );
                if let (Ok(forwarded), Some(canvas)) = (forwarded, canvas()) {
                    let _ = canvas.dispatch_event(&forwarded);
                }
            });
        }
        {
            let (input_ref, shared) = (input.clone(), shared.clone());
            listen(&input, "blur", move |event| {
                shared.on_blur(&input_ref, &event);
            });
        }
        {
            let shared = shared.clone();
            listen(&document, "touchstart", move |_| shared.expected.set(false));
        }
        {
            // Browsers open the keyboard only for a focus inside the handler of a tap, and an
            // input focused before the tap may hold no keyboard.
            let (input_ref, shared) = (input.clone(), shared.clone());
            listen(&document, "touchend", move |event| {
                let prepared = shared.prepared.replace(false);
                let on_field = lifted_at(&event)
                    .zip(shared.field.get())
                    .is_some_and(|(at, field)| reach(field).contains(at));
                // A scroll cancels the prepared tap, even if it ends on the focused field.
                if (shared.expected.replace(false) || (prepared && on_field))
                    && !(is_focused(&input_ref)
                        && web_sys::window().is_some_and(|w| keyboard_visible(&w)))
                {
                    shared.blur(&input_ref);
                    focus(&input_ref);
                }
            });
        }
        Some(Self {
            input,
            shared,
            lines: None,
        })
    }
}

/// winit calls `canvas.focus()` on every pointer down, before a finger has had a chance to
/// scroll. Take the canvas out of the tab order just for the duration of that event. A canvas
/// without a tabindex can't take focus, but still receives the pointer events.
fn keep_keyboard_focus(
    document: &web_sys::Document,
    input: web_sys::HtmlInputElement,
    lines: web_sys::HtmlInputElement,
) {
    let removed = Rc::new(Cell::new(None));
    let restore = removed.clone();
    let before =
        Closure::<dyn FnMut(web_sys::PointerEvent)>::new(move |event: web_sys::PointerEvent| {
            if event.pointer_type() != "touch" || !(is_focused(&input) || is_focused(&lines)) {
                return;
            }
            let Some(canvas) = canvas().filter(|c| event.target() == Some(c.clone().into())) else {
                return;
            };
            if let Some(index) = canvas.get_attribute("tabindex") {
                let _ = canvas.remove_attribute("tabindex");
                removed.set(Some((canvas, index)));
            }
        });
    let _ = document.add_event_listener_with_callback_and_bool(
        "pointerdown",
        before.as_ref().unchecked_ref(),
        true,
    );
    before.forget();
    listen(document, "pointerdown", move |_| {
        if let Some((canvas, index)) = restore.take() {
            let _ = canvas.set_attribute("tabindex", &index);
        }
    });
}

/// Where the finger of a `touchend` lifted, in the canvas's coordinates.
fn lifted_at(event: &web_sys::Event) -> Option<iced::Point> {
    let touch = event
        .dyn_ref::<web_sys::TouchEvent>()?
        .changed_touches()
        .get(0)?;
    let canvas = canvas()?.get_bounding_client_rect();
    #[allow(clippy::cast_possible_truncation)]
    Some(iced::Point::new(
        (f64::from(touch.client_x()) - canvas.left()) as f32 / INTERFACE.get(),
        (f64::from(touch.client_y()) - canvas.top()) as f32 / INTERFACE.get(),
    ))
}

/// The area around a field a finger takes it in, as `icara::hit_area` grows it.
fn reach(field: iced::Rectangle) -> iced::Rectangle {
    let grow = |size: f32| (icara::density::TOUCH_TARGET - size).max(0.0) / 2.0;
    field.expand(iced::Padding {
        top: grow(field.height),
        bottom: grow(field.height),
        left: grow(field.width),
        right: grow(field.width),
    })
}

fn is_focused(input: &web_sys::HtmlInputElement) -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.active_element())
        .is_some_and(|e| e.is_same_node(Some(input)))
}

fn focus(input: &web_sys::HtmlInputElement) {
    let options = web_sys::FocusOptions::new();
    options.set_prevent_scroll(true);
    let _ = input.focus_with_options(&options);
}

impl WebKeyboard {
    fn set_text(&self, value: &str, selection: Range<usize>) {
        *self.shared.known.borrow_mut() = (value.to_owned(), selection.clone());
        self.input.set_value(value);
        let _ = self.input.set_selection_range(
            utf16_offset(value, selection.start),
            utf16_offset(value, selection.end),
        );
    }

    fn place(&self, bounds: iced::Rectangle) {
        self.shared.field.set(Some(bounds));
        let bounds = bounds * INTERFACE.get();
        let _ = self.input.set_attribute(
            "style",
            &format!(
                "{INPUT_STYLE}; left: {}px; top: {}px; width: {}px; height: {}px",
                bounds.x, bounds.y, bounds.width, bounds.height
            ),
        );
    }
}

impl Keyboard for WebKeyboard {
    fn expect(&self) {
        self.shared.expected.set(true);
    }

    fn prepare(&self, bounds: Option<iced::Rectangle>) {
        self.shared.prepared.set(bounds.is_some());
        match bounds {
            Some(bounds) => self.place(bounds),
            None if !self.shared.wanted.get() => self.shared.blur(&self.input),
            None => {}
        }
    }

    fn show(&self, bounds: iced::Rectangle) {
        self.shared.shown.set(true);
        self.shared.settle_later(&self.input);
        self.place(bounds);
        self.shared.edit.borrow_mut().take();
        // A pointer lift can show the field before touchend gets to open the keyboard.
        self.shared.wanted.set(true);
        if !is_focused(&self.input) {
            focus(&self.input);
        }
    }

    fn sync(&self, value: &str, selection: Range<usize>) {
        if self.input.type_() == "password" {
            self.input.set_value("");
            self.input.set_type("text");
        }
        self.set_text(value, selection);
    }

    fn sync_password(&self, value: &str, selection: Range<usize>) {
        self.input.set_type("password");
        self.set_text(value, selection);
    }

    fn hide(&self) {
        self.shared.hidden.set(true);
        self.shared.settle_later(&self.input);
    }

    fn hide_password(&self) {
        // A different field may already own the shared input.
        if self.input.type_() == "password" {
            self.shared.clear_password(&self.input);
            self.shared.shown.set(false);
            self.hide();
        }
    }

    fn take(&self) -> Option<Edit> {
        self.shared.edit.borrow_mut().take()
    }

    fn lines(&self) -> Option<&dyn Keyboard> {
        self.lines.as_deref().map(|lines| lines as &dyn Keyboard)
    }
}

#[cfg(feature = "web-harness")]
pub fn password_keyboard(value: &str) -> impl FnOnce() {
    let keyboard = WebKeyboard::new().expect("a page with a body");
    keyboard.expect();
    keyboard.show(iced::Rectangle::default());
    keyboard.sync_password(value, 0..value.len());
    move || keyboard.hide_password()
}
