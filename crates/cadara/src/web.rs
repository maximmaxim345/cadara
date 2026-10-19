//! The browser around the canvas: the canvas covers the visible part of the
//! page, so the layout follows the window and the on-screen keyboard.

use wasm_bindgen::prelude::Closure;
use wasm_bindgen::JsCast;

/// Listens to the browser's resizes.
pub fn install() {
    let Some(window) = web_sys::window() else {
        return;
    };
    listen(&window, "resize", |_| fit_canvas());
    if let Some(viewport) = window.visual_viewport() {
        listen(&viewport, "resize", |_| fit_canvas());
        listen(&viewport, "scroll", |_| fit_canvas());
    }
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

fn canvas() -> Option<web_sys::Element> {
    web_sys::window()?
        .document()?
        .query_selector("canvas")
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
    // The page takes no finger gestures of its own, so fingers reach the app.
    let _ = canvas.set_attribute(
        "style",
        &format!(
            "display: block; position: fixed; left: {left}px; top: {top}px; \
             width: {width}px; height: {height}px; touch-action: none"
        ),
    );
}
