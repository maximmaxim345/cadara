use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use image::RgbaImage;
use js_sys::{Array, Uint8Array};
use project::Attachment;
use wasm_bindgen::prelude::{wasm_bindgen, JsError, JsValue};
use wasm_bindgen::JsCast;

use super::{half, levels, Awaited, Levels, MOST_PIXELS};
use crate::viewport::appearance::refine;
use crate::viewport::web_worker::{self, Answering};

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

/// A worker decoding one file, ended once it answered or with this.
#[derive(Debug)]
struct Worker {
    reply: Rc<RefCell<Option<Reply>>>,
    _answering: Answering,
}

#[derive(Debug)]
pub(super) struct Job {
    /// `None` when none starts, so the page decodes the file.
    worker: Option<Worker>,
    file: Arc<Attachment>,
    max_size: u32,
}

impl Job {
    pub(super) fn start(file: Arc<Attachment>, max_size: u32, awaited: Arc<Awaited>) -> Self {
        let worker = Worker::start(&file, max_size, Arc::clone(&awaited))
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
        Some(levels(&self.file, self.max_size, MOST_PIXELS))
    }
}

impl Worker {
    fn start(file: &[u8], max_size: u32, awaited: Arc<Awaited>) -> Result<Self, JsValue> {
        let reply = Rc::new(RefCell::new(None));
        let landed = Rc::clone(&reply);
        let file = Uint8Array::from(file);
        let answering = Answering::ask(
            &SCRIPT.with(Clone::clone)?,
            &Array::of2(&file, &max_size.into()),
            &Array::of1(&file.buffer()),
            move |data| {
                *landed.borrow_mut() = Some(data.map_or(Reply::NotStarted, |data| {
                    Reply::Decoded(data.dyn_into().map_err(|failed: JsValue| {
                        failed
                            .as_string()
                            .unwrap_or_else(|| "the worker's reply is damaged".into())
                    }))
                }));
                awaited.end();
                refine();
            },
        )?;
        Ok(Self {
            reply,
            _answering: answering,
        })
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
    let levels = levels(file, max_size, MOST_PIXELS).map_err(|e| JsError::new(&e))?;
    let (width, height) = levels[0].dimensions();
    let reply = Array::of2(&width.into(), &height.into());
    for level in &levels {
        reply.push(&Uint8Array::from(level.as_raw().as_slice()));
    }
    Ok(reply)
}
