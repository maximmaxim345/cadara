use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use image::RgbaImage;
use js_sys::{Array, Uint8Array};
use wasm_bindgen::prelude::{wasm_bindgen, Closure, JsError, JsValue};
use wasm_bindgen::JsCast;

use super::{half, levels, Awaited, File, Levels};
use crate::viewport::appearance::refine;
use crate::viewport::web_worker;

thread_local! {
    static SCRIPT: Result<String, JsValue> = web_worker::script_url(include_str!("web.js"));
}

/// How a worker answers.
#[derive(Debug)]
enum Reply {
    /// The width and height of the image and the pixels of each level, or why the file is none.
    Decoded(Result<Array, String>),
    /// The worker never started this program.
    NotStarted,
}

/// A worker decoding one file, ended with this.
#[derive(Debug)]
struct Worker {
    handle: web_sys::Worker,
    reply: Rc<RefCell<Option<Reply>>>,
    _on_message: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _on_error: Closure<dyn FnMut(web_sys::Event)>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.handle.terminate();
    }
}

#[derive(Debug)]
pub(super) struct Job {
    /// `None` when none starts, so the page decodes the file.
    worker: Option<Worker>,
    file: File,
    max_size: u32,
}

impl Job {
    pub(super) fn start(file: File, max_size: u32, awaited: Arc<Awaited>) -> Self {
        let worker = Worker::start(file.bytes(), max_size, &awaited)
            .inspect_err(|e| log::warn!("starting the worker of a reference image failed: {e:?}"))
            .ok();
        if worker.is_none() {
            awaited.end();
            refine();
        }
        Self {
            worker,
            file,
            max_size,
        }
    }

    pub(super) fn landed(&mut self) -> Option<Result<Levels, String>> {
        if let Some(worker) = &self.worker {
            match worker.reply.take()? {
                Reply::Decoded(Ok(reply)) => {
                    return Some(
                        read(&reply).ok_or_else(|| "the worker's reply is damaged".into()),
                    );
                }
                Reply::Decoded(Err(e)) => return Some(Err(e)),
                Reply::NotStarted => {
                    log::warn!("the page decodes a reference image, its worker did not start")
                }
            }
        }
        Some(levels(self.file.bytes(), self.max_size))
    }
}

impl Worker {
    fn start(file: &[u8], max_size: u32, awaited: &Arc<Awaited>) -> Result<Self, JsValue> {
        let handle = web_worker::start(&SCRIPT.with(Clone::clone)?)?;
        let reply = Rc::new(RefCell::new(None));
        let land = |reply: &Rc<RefCell<Option<Reply>>>| {
            let (reply, awaited) = (Rc::clone(reply), Arc::clone(awaited));
            move |landed| {
                *reply.borrow_mut() = Some(landed);
                awaited.end();
                refine();
            }
        };
        let landed = land(&reply);
        let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(
            move |event: web_sys::MessageEvent| {
                let data = event.data();
                landed(match data.as_string() {
                    Some(failed) => Reply::Decoded(Err(failed)),
                    None => data
                        .dyn_into()
                        .map_or(Reply::NotStarted, |levels| Reply::Decoded(Ok(levels))),
                });
            },
        );
        let landed = land(&reply);
        let on_error =
            Closure::<dyn FnMut(web_sys::Event)>::new(move |_| landed(Reply::NotStarted));
        handle.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        handle.set_onerror(Some(on_error.as_ref().unchecked_ref()));
        let worker = Self {
            handle,
            reply,
            _on_message: on_message,
            _on_error: on_error,
        };
        let file = Uint8Array::from(file);
        worker.handle.post_message_with_transfer(
            &Array::of3(&wasm_bindgen::module(), &file, &max_size.into()),
            &Array::of1(&file.buffer()),
        )?;
        Ok(worker)
    }
}

fn read(reply: &Array) -> Option<Levels> {
    let number = |at| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the worker wrote a u32"
        )]
        reply.get(at).as_f64().map(|n| n as u32)
    };
    let mut size = (number(0)?, number(1)?);
    let mut levels = Vec::new();
    for pixels in reply.iter().skip(2) {
        let pixels: Uint8Array = pixels.dyn_into().ok()?;
        levels.push(RgbaImage::from_raw(size.0, size.1, pixels.to_vec())?);
        size = half(size);
    }
    (!levels.is_empty()).then_some(levels)
}

/// Runs inside the worker: the width and height of the image `file` holds and the pixels of each level.
///
/// # Errors
/// Returns why `file` is no readable image.
#[wasm_bindgen]
pub fn serve_image(file: &[u8], max_size: u32) -> Result<Array, JsError> {
    let levels = levels(file, max_size).map_err(|e| JsError::new(&e))?;
    let (width, height) = levels[0].dimensions();
    let reply = Array::of2(&width.into(), &height.into());
    for level in &levels {
        reply.push(&Uint8Array::from(level.as_raw().as_slice()));
    }
    Ok(reply)
}
