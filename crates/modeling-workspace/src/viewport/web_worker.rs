//! Web Workers running a second instance of this program for work of the renderer.

use js_sys::Array;
use wasm_bindgen::prelude::JsValue;

/// The URL of the worker script `script`, `GLUE` in it standing for the URL of this program's
/// JavaScript glue, which the page sets as `cadaraGlue`.
pub(super) fn script_url(script: &str) -> Result<String, JsValue> {
    let glue = js_sys::Reflect::get(&js_sys::global(), &"cadaraGlue".into())?
        .as_string()
        .ok_or("The page did not provide cadaraGlue")?;
    let script = script.replace("GLUE", &glue);
    // Chrome refuses module workers from Blob URLs on a page opened from a file.
    if glue.starts_with("data:") {
        let script = js_sys::encode_uri_component(&script);
        return Ok(format!("data:text/javascript;charset=utf-8,{script}"));
    }
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("text/javascript");
    let blob =
        web_sys::Blob::new_with_str_sequence_and_options(&Array::of1(&script.into()), &options)?;
    web_sys::Url::create_object_url_with_blob(&blob)
}

/// Starts a worker running the script at `url`.
pub(super) fn start(url: &str) -> Result<web_sys::Worker, JsValue> {
    let options = web_sys::WorkerOptions::new();
    options.set_type(web_sys::WorkerType::Module);
    web_sys::Worker::new_with_options(url, &options)
}
