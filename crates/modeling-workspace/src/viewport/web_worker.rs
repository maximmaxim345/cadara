//! Web Workers running a second instance of this program for work that would hold up the page.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::Array;
use wasm_bindgen::prelude::{Closure, JsValue};
use wasm_bindgen::JsCast;

/// The URL of the worker script `script`, `GLUE` in it standing for the URL of this program's
/// JavaScript glue, which the page sets as `cadaraGlue`.
///
/// # Errors
/// Returns why the browser makes none, such as a page that did not set `cadaraGlue`.
pub fn script_url(script: &str) -> Result<String, JsValue> {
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

/// A worker answering one request, ended once it answered or with this.
#[derive(Debug)]
pub struct Answering {
    worker: web_sys::Worker,
    _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _on_error: Closure<dyn FnMut(web_sys::Event)>,
}

impl Drop for Answering {
    fn drop(&mut self) {
        self.worker.terminate();
    }
}

impl Answering {
    /// Starts a worker running the script at `url` and posts it this program's module and then
    /// `request`, whose buffers in `transfer` move to it. `answered` takes what the script posts,
    /// `None` when that is null or the worker failed, as when it could not start this program.
    ///
    /// # Errors
    /// Returns why no worker started or took the request, `answered` never being called.
    pub fn ask(
        url: &str,
        request: &Array,
        transfer: &Array,
        answered: impl FnOnce(Option<JsValue>) + 'static,
    ) -> Result<Self, JsValue> {
        let worker = start(url)?;
        let ended = worker.clone();
        let answered = move |reply| {
            // Its memory holds a copy of the request and what the answer took.
            ended.terminate();
            answered(reply);
        };
        let answered = Rc::new(RefCell::new(Some(answered)));
        let failed = Rc::clone(&answered);
        let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
            move |event: web_sys::MessageEvent| {
                let answered = answered.borrow_mut().take();
                if let Some(answered) = answered {
                    let data = event.data();
                    answered((!data.is_null()).then_some(data));
                }
            },
        );
        let on_error = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
            let answered = failed.borrow_mut().take();
            if let Some(answered) = answered {
                answered(None);
            }
        });
        worker.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        worker.set_onerror(Some(on_error.as_ref().unchecked_ref()));
        let answering = Self {
            worker,
            _on_message: on_message,
            _on_error: on_error,
        };
        let message = Array::of1(&wasm_bindgen::module()).concat(request);
        answering
            .worker
            .post_message_with_transfer(&message, transfer)?;
        Ok(answering)
    }
}
