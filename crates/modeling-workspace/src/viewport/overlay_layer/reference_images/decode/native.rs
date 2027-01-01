use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};

use project::Attachment;

use super::{levels, Awaited, Buffer, Levels, MOST_PIXELS};
use crate::viewport::appearance::refine;

type Outcome = Result<Levels, String>;

/// The pixels of one part of an image.
#[derive(Debug)]
pub(super) struct Strip(Buffer);

impl Strip {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn into_bytes(self) -> Buffer {
        self.0
    }
}

fn decode(file: &[u8], max_size: u32) -> Outcome {
    let levels = levels(file, max_size, MOST_PIXELS)?;
    let first = &levels[0];
    let (size, channels) = ((first.width, first.height), first.channels);
    let mut strips = Vec::new();
    // Each level goes before the next one is cut.
    for level in levels {
        strips.extend(level.strips().map(|strip| Strip(strip.into())));
    }
    Ok(Levels::new(size, channels, strips).expect("they are of the levels just made"))
}

/// Held while a file decodes, which nothing can stop, so the next one waits for a dropped one.
pub(super) static TURN: Mutex<()> = Mutex::new(());

/// A decoding thread. Dropping this lets it end without anyone waiting for it.
#[derive(Debug)]
pub(super) struct Job(Mutex<Receiver<Outcome>>);

/// Asks for a frame once dropped, when the outcome is sent or the thread died.
struct Landing {
    send: Option<Sender<Outcome>>,
    awaited: Arc<Awaited>,
}

impl Drop for Landing {
    fn drop(&mut self) {
        self.send = None;
        self.awaited.end();
        refine();
    }
}

impl Job {
    pub(super) fn start(file: Arc<Attachment>, max_size: u32, awaited: Arc<Awaited>) -> Self {
        let (send, landed) = channel();
        let landing = Landing {
            send: Some(send),
            awaited,
        };
        let started = std::thread::Builder::new()
            .name("cadara-image".into())
            .spawn(move || {
                let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
                if !landing.awaited.0.load(Ordering::SeqCst) {
                    return;
                }
                let outcome = decode(&file, max_size);
                drop(turn);
                if let Some(send) = &landing.send {
                    // Nobody waits for an image no longer shown.
                    let _ = send.send(outcome);
                }
            });
        if let Err(e) = started {
            log::error!("starting the thread of a reference image failed: {e}");
        }
        Self(Mutex::new(landed))
    }

    pub(super) fn landed(&mut self) -> Option<Outcome> {
        let landed = self
            .0
            .get_mut()
            .expect("no holder of the lock panics")
            .try_recv();
        match landed {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the decoder stopped".into())),
        }
    }
}
