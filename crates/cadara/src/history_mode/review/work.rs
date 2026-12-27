//! What a review works out by replaying the project: on a thread, or in the browser, which has
//! none, on the page between two frames.

#[cfg(target_arch = "wasm32")]
use iced::time::{Duration, Instant};
use merge_review::{review_left, Review, Session};
use project::{BranchId, MergeProposal, ModuleRegistry, Project, ReviewItem};
use serde_json::Value;
use std::sync::Arc;

/// How long a step waits in the browser, so a frame draws what the press before it changed.
#[cfg(target_arch = "wasm32")]
const FRAME: Duration = Duration::from_millis(20);

/// An item with the value chosen for it, `None` to take the choice back.
pub type Choice = (ReviewItem, Option<Value>);

/// A step that replays the project.
pub enum Step {
    /// Works out the merge of the branch into the open one of this copy of the project.
    Propose(Box<Project>, BranchId),
    /// Lists the items left in the open branch of this copy of the project.
    Left(Box<Project>),
    /// Lists what there is to look at.
    List(Box<MergeProposal>),
    Choose(Box<Session>, Box<Choice>),
    /// Works the merge out again on this copy of the changed project.
    Refresh(Box<Session>, Box<Project>),
}

/// What a step came to.
pub enum Outcome {
    /// Another step follows.
    Next(Step),
    Done(Box<Worked>),
    Failed(String),
}

/// A review a step worked out.
pub struct Worked {
    /// `None` for the items left.
    pub session: Option<Box<Session>>,
    pub listed: Listed,
    /// The items whose choice went with them.
    pub dropped: Vec<ReviewItem>,
    /// Why a choice was refused, which left the review as it was.
    pub refused: Option<(ReviewItem, String)>,
}

/// What a review shows, also while the next step has the session.
#[derive(Clone)]
pub struct Listed {
    pub review: Review,
    /// How much the merge brings, empty for the items left.
    pub brings: String,
    /// The open branch before the merge, the source and the result, for the items left all the
    /// open branch as it is.
    pub states: [Arc<Project>; 3],
}

impl Listed {
    pub fn of(session: &Session) -> Self {
        let proposal = session.proposal();
        Self {
            review: session.review().clone(),
            brings: session.brings().to_owned(),
            states: [proposal.before(), proposal.source(), proposal.result()].map(Arc::clone),
        }
    }
}

impl Step {
    fn run(self, reg: &ModuleRegistry) -> Outcome {
        let done = |session: Session, dropped, refused| {
            Outcome::Done(Box::new(Worked {
                listed: Listed::of(&session),
                session: Some(Box::new(session)),
                dropped,
                refused,
            }))
        };
        match self {
            Self::Left(project) => match review_left(&project, reg) {
                Ok(review) => {
                    let project = Arc::new(*project);
                    Outcome::Done(Box::new(Worked {
                        session: None,
                        listed: Listed {
                            review,
                            brings: String::new(),
                            states: [(); 3].map(|()| Arc::clone(&project)),
                        },
                        dropped: Vec::new(),
                        refused: None,
                    }))
                }
                Err(error) => Outcome::Failed(error.to_string()),
            },
            Self::Propose(project, from) => match project.propose_merge(reg, from) {
                Ok(proposal) => Outcome::Next(Self::List(Box::new(proposal))),
                Err(error) => Outcome::Failed(error.to_string()),
            },
            Self::List(proposal) => match Session::new(*proposal, reg) {
                Ok(session) => done(session, Vec::new(), None),
                Err(error) => Outcome::Failed(error.to_string()),
            },
            Self::Choose(mut session, choice) => {
                let (item, value) = *choice;
                match session.choose(reg, &item, value) {
                    Ok(dropped) => done(*session, dropped, None),
                    Err(error) => done(*session, Vec::new(), Some((item, error.to_string()))),
                }
            }
            Self::Refresh(mut session, project) => match session.refresh(&project, reg) {
                Ok(dropped) => done(*session, dropped, None),
                Err(error) => Outcome::Failed(error.to_string()),
            },
        }
    }
}

/// Runs one step after the other.
#[derive(Default)]
pub enum Worker {
    #[default]
    Idle,
    /// A thread runs the steps.
    #[cfg(not(target_arch = "wasm32"))]
    Away(std::sync::mpsc::Receiver<Outcome>),
    /// The step waits for a frame since then.
    #[cfg(target_arch = "wasm32")]
    Waiting(Instant, Step),
}

impl Worker {
    pub const fn busy(&self) -> bool {
        !matches!(self, Self::Idle)
    }

    /// Starts `step`, which the worker is idle for.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn start(&mut self, step: Step, reg: &ModuleRegistry) {
        let (send, receive) = std::sync::mpsc::channel();
        let reg = reg.clone();
        workspace_kit::background::spawn_kernel_work(move || {
            let mut step = step;
            let outcome = loop {
                match step.run(&reg) {
                    Outcome::Next(next) => step = next,
                    outcome => break outcome,
                }
            };
            // Nobody listens once the review closed.
            let _ = send.send(outcome);
            workspace_kit::background::wake();
        });
        *self = Self::Away(receive);
    }

    #[cfg(target_arch = "wasm32")]
    pub fn start(&mut self, step: Step, _reg: &ModuleRegistry) {
        *self = Self::Waiting(Instant::now(), step);
    }

    /// What the steps came to once they are done, which leaves the worker idle.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn poll(&mut self, _reg: &ModuleRegistry) -> Option<Outcome> {
        use std::sync::mpsc::TryRecvError;
        let Self::Away(steps) = self else {
            return None;
        };
        let outcome = match steps.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Outcome::Failed(texts::untranslated("The work stopped early.").into())
            }
        };
        *self = Self::Idle;
        Some(outcome)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn poll(&mut self, reg: &ModuleRegistry) -> Option<Outcome> {
        if !matches!(self, Self::Waiting(since, _) if since.elapsed() >= FRAME) {
            return None;
        }
        let Self::Waiting(_, step) = std::mem::take(self) else {
            return None;
        };
        match step.run(reg) {
            Outcome::Next(next) => {
                self.start(next, reg);
                None
            }
            outcome => Some(outcome),
        }
    }
}
