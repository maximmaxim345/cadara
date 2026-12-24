//! Questions of Measure to the kernel, answered away from the drawing thread.

use model_io::measure::{Answer, Question};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

#[cfg(not(target_arch = "wasm32"))]
use native::Work;
#[cfg(target_arch = "wasm32")]
use web::Work;

/// The questions the kernel works on.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// Whether the kernel still works on a question.
#[cfg(debug_driver)]
pub fn computing() -> bool {
    RUNNING.load(Ordering::SeqCst) > 0
}

/// Counts a question the kernel works on until this drops.
struct Running;

impl Running {
    fn start() -> Self {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A question and its answer. Dropping the last clone stops the work on it.
#[derive(Debug, Clone)]
pub(super) struct Job {
    answer: Arc<OnceLock<Answer>>,
    _work: Arc<Work>,
}

impl Job {
    /// Asks the kernel `question`, which wakes the app when the answer lands later than this returns.
    pub(super) fn ask(question: Question) -> Self {
        let answer = Arc::new(OnceLock::new());
        let work = Work::start(question, Arc::clone(&answer));
        Self {
            answer,
            _work: Arc::new(work),
        }
    }

    /// The answer once it landed.
    pub(super) fn answer(&self) -> Option<&Answer> {
        self.answer.get()
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::{Answer, Arc, OnceLock, Question, Running};
    use occara::shape::Stop;
    use std::sync::mpsc;
    use std::time::Duration;

    /// How long the drawing thread waits for an answer, so the panel shows a quick one at once.
    const WAIT: Duration = Duration::from_millis(16);

    /// Stops the kernel's work when dropped.
    #[derive(Debug)]
    pub struct Work(Arc<Stop>);

    impl Drop for Work {
        fn drop(&mut self) {
            self.0.stop();
        }
    }

    impl Work {
        pub fn start(question: Question, answer: Arc<OnceLock<Answer>>) -> Self {
            let stop = Arc::new(Stop::default());
            let stopped = Arc::clone(&stop);
            let running = Running::start();
            let (landing, landed) = mpsc::channel::<()>();
            crate::background::spawner().spawn(Box::new(move || {
                // Dropped last, also when the kernel's work panics.
                let _landing = landing;
                let _running = running;
                let _ = answer.set(question.answer(&stopped));
            }));
            // Nothing is ever sent, the wait ends early when the thread drops its side.
            let _ = landed.recv_timeout(WAIT);
            Self(stop)
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use super::{Answer, Arc, OnceLock, Question, Running};
    use js_sys::{Array, Uint8Array};
    use model_io::measure::{remote, Measurement};
    use modeling_workspace::viewport::web_worker::{script_url, Answering};
    use occara::shape::Stop;
    use wasm_bindgen::prelude::{wasm_bindgen, JsError, JsValue};
    use wasm_bindgen::JsCast;

    thread_local! {
        static SCRIPT: Result<String, JsValue> = script_url(include_str!("web.js"));
    }

    /// The worker of a large question, ended once it answered or when dropped.
    #[derive(Debug)]
    pub struct Work {
        _worker: Option<Answering>,
    }

    impl Work {
        /// Has a Web Worker answer a large question, and the page any other and those no worker
        /// starts for.
        pub fn start(question: Question, answer: Arc<OnceLock<Answer>>) -> Self {
            let question = Arc::new(question);
            let worker = question
                .large()
                .then(|| ask(&question, &answer))
                .and_then(|asked| {
                    asked
                        .inspect_err(|e| log::warn!("starting the worker of Measure failed: {e:?}"))
                        .ok()
                });
            if worker.is_none() {
                let _ = answer.set(question.answer(&Stop::default()));
            }
            Self { _worker: worker }
        }
    }

    fn ask(question: &Arc<Question>, answer: &Arc<OnceLock<Answer>>) -> Result<Answering, JsValue> {
        let bytes = remote::write(question).map_err(|e| JsValue::from(e.to_string()))?;
        let bytes = Uint8Array::from(bytes.as_slice());
        let (question, answer) = (Arc::clone(question), Arc::clone(answer));
        let running = Running::start();
        Answering::ask(
            &SCRIPT.with(Clone::clone)?,
            &Array::of1(&bytes),
            &Array::of1(&bytes.buffer()),
            move |reply| {
                let answered = match reply {
                    Some(reply) => read(&reply).unwrap_or_else(|| {
                        log::warn!("the worker of Measure failed: {reply:?}");
                        nothing(&question)
                    }),
                    None => {
                        log::warn!("the page measures, the worker of Measure did not start");
                        question.answer(&Stop::default())
                    }
                };
                let _ = answer.set(answered);
                drop(running);
                crate::background::wake();
            },
        )
    }

    fn read(reply: &JsValue) -> Option<Answer> {
        let json: &Uint8Array = reply.dyn_ref()?;
        serde_json::from_slice(&json.to_vec()).ok()
    }

    /// The answer to a `question` the kernel failed at.
    fn nothing(question: &Question) -> Answer {
        match question {
            Question::Targets(_) => Answer::Targets(Measurement {
                failed: true,
                ..Measurement::default()
            }),
            Question::Body(_) => Answer::Body(None),
        }
    }

    /// Runs inside the worker: the answer to `question` as JSON.
    ///
    /// # Errors
    /// Returns why the kernel can't read `question`.
    #[wasm_bindgen]
    pub fn serve_measure(question: &[u8]) -> Result<Vec<u8>, JsError> {
        Ok(serde_json::to_vec(&remote::answer(question)?)?)
    }
}
