//! Comparing the pairs of a check outside the page, which has no threads.

use assembly_module::interference::Check;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

/// What comes back from where [`AWAY`] runs a check.
pub enum Answer {
    /// The reply for the next pair, as [`assembly_module::interference::serve`] writes it.
    Compared(Vec<u8>),
    /// It broke down on the next pair and is gone.
    BrokeDown,
    /// It never started.
    NeverStarted,
}

/// Runs [`assembly_module::interference::serve`] on a request away from the page until what it
/// returns drops, `None` when it can't.
pub type Away = fn(Vec<u8>, Box<dyn FnMut(Answer)>) -> Option<Box<dyn Any>>;

/// Where checks run, set by the app before the first one.
pub static AWAY: OnceLock<Away> = OnceLock::new();

/// Who compares the next pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Away,
    /// Nobody until a new one starts, since the last broke down.
    Nobody,
    Page,
}

/// What compares the pairs of one check.
#[derive(Debug)]
pub struct Runner {
    worker: RefCell<Option<Box<dyn Any>>>,
    next: Rc<Cell<Next>>,
}

impl Runner {
    pub fn start(check: &Arc<Check>) -> Self {
        let runner = Self {
            worker: RefCell::new(None),
            next: Rc::new(Cell::new(Next::Page)),
        };
        runner.launch(check);
        runner
    }

    fn launch(&self, check: &Arc<Check>) {
        let next = Rc::clone(&self.next);
        let landing = Arc::downgrade(check);
        let answered = Box::new(move |answer| {
            let Some(check) = landing.upgrade() else {
                return;
            };
            match answer {
                Answer::Compared(reply) => check.land(Some(&reply)),
                Answer::BrokeDown => {
                    check.land(None);
                    next.set(Next::Nobody);
                }
                Answer::NeverStarted => next.set(Next::Page),
            }
            crate::background::wake();
        });
        let worker = AWAY
            .get()
            .zip(check.request().ok())
            .and_then(|(away, request)| away(request, answered));
        self.next
            .set(worker.as_ref().map_or(Next::Page, |_| Next::Away));
        self.worker.replace(worker);
        crate::background::wake();
    }

    /// Starts anew after a breakdown, or compares one pair here when nothing else can.
    pub fn go_on(&self, check: &Arc<Check>) {
        if check.done() || check.stopped() {
            self.worker.replace(None);
            return;
        }
        match self.next.get() {
            Next::Away => {}
            Next::Nobody => self.launch(check),
            Next::Page => {
                check.step();
                crate::background::wake();
            }
        }
    }
}
