use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use js_sys::{Array, Uint8Array};
use project::Attachment;
use wasm_bindgen::prelude::{wasm_bindgen, JsError, JsValue};
use wasm_bindgen::JsCast;

use super::{levels, Awaited, Buffer, Levels, MOST_PIXELS};
use crate::viewport::appearance::refine;
use crate::viewport::web_worker::{self, Answering};

thread_local! {
    static SCRIPT: Result<String, JsValue> = web_worker::script_url(include_str!("web.js"));
}

/// The pixels of one part of an image, outside the memory of the page's program, which never
/// shrinks.
#[derive(Debug)]
pub(super) struct Strip(Uint8Array);

impl Strip {
    pub(super) fn len(&self) -> usize {
        self.0.length() as usize
    }

    pub(super) fn into_bytes(self) -> Buffer {
        self.0.to_vec().into()
    }
}

/// How a worker answers.
#[derive(Debug)]
enum Reply {
    /// What [`serve_image`] returns, or why the file is none.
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
        let reply = reply(&self.file, self.max_size);
        Some(reply.map(|reply| read(&reply).expect("the page wrote it")))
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
    let size = (number(0)?, number(1)?);
    let strips = reply.iter().skip(3).map(|strip| strip.dyn_into().ok());
    let strips = strips
        .map(|strip| strip.map(Strip))
        .collect::<Option<_>>()?;
    Levels::new(size, number(2)? as usize, strips)
}

/// The width, the height and the channels of the image `file` holds and the strips of its levels.
fn reply(file: &[u8], max_size: u32) -> Result<Array, String> {
    let levels = levels(file, max_size, MOST_PIXELS)?;
    let first = &levels[0];
    let channels = first.channels as u32;
    let reply = Array::of3(&first.width.into(), &first.height.into(), &channels.into());
    for level in levels {
        for strip in level.strips() {
            reply.push(&Uint8Array::from(strip));
        }
    }
    Ok(reply)
}

/// Runs inside the worker: the width, the height and the channels of the image `file` holds and
/// the strips of its levels.
///
/// # Errors
/// Returns why `file` is no readable image.
#[wasm_bindgen]
pub fn serve_image(file: &[u8], max_size: u32) -> Result<Array, JsError> {
    reply(file, max_size).map_err(|e| JsError::new(&e))
}
