//! One bounded, explicitly finalized job per grant. No worker can publish
//! after the slot expires or is cancelled, even if the kernel finishes later.
use super::super::design::inspection::GeometryKey;
use super::{Call, Error, Grant, Tool};
use desktop_mcp::policy::{Operation, ThreadReply, MAX_OPERATIONS};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(super) struct Job {
    id: Uuid,
    request: Uuid,
    preview: bool,
    started: Instant,
    chunks: Vec<Vec<Operation>>,
    /// The operations of all chunks as the client sent them.
    sent: Vec<Value>,
    /// What it was finalized with, which another finalize has to repeat.
    replies: Vec<ThreadReply>,
    state: State,
}
enum State {
    Staging,
    Running,
    Done(Result<Value, Error>),
}

impl Job {
    pub fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) >= Duration::from_secs(300)
    }
    fn count(&self) -> usize {
        self.chunks.iter().map(Vec::len).sum()
    }
    /// Ends it, unless it is done already.
    fn cancel(&mut self) {
        if !matches!(self.state, State::Done(_)) {
            self.chunks.clear();
            self.sent.clear();
            self.state = State::Done(Err(Error::Cancelled));
        }
    }
    fn status(&self) -> Value {
        let state = match self.state {
            State::Staging => "staging",
            State::Running => "running",
            State::Done(Ok(_)) => "complete",
            State::Done(Err(Error::Cancelled)) => "cancelled",
            State::Done(Err(_)) => "failed",
        };
        let mut status = json!({"job":self.id,"state":state,"chunks":self.chunks.len(),"operations":self.count()});
        if let State::Done(Err(error)) = &self.state {
            status["error"] = json!(error.to_string());
            status["code"] = json!(error.code());
            status["next"] = json!(error.next());
            if let Error::Operation { index, .. } = error {
                status["operation_index"] = json!(index);
            }
        }
        status
    }
}

impl Grant {
    pub fn expire_job(&mut self, now: Instant) {
        if self.job.as_ref().is_some_and(|job| job.expired(now)) {
            self.job = None;
        }
    }

    // A discarded trial or a cancelled job must not be reinterpreted as
    // consent to a different edit with the same id on this revision.
    pub(super) fn check_request(&self, call: &Call) -> Result<(), Error> {
        let Some((_, request)) = call.edit() else {
            return Ok(());
        };
        if matches!(
            call.tool(),
            Tool::StageChunk { .. } | Tool::FinalizeBatch { .. }
        ) && self
            .job
            .as_ref()
            .is_some_and(|job| job.request == request && !job.expired(Instant::now()))
        {
            return Ok(());
        }
        if self.reserved.contains(&request) {
            return Err(Error::Reused);
        }
        if matches!(
            call.tool(),
            Tool::Batch { .. } | Tool::StageChunk { index: 0, .. }
        ) && self.reserved.len() >= 4096
        {
            return Err(Error::TooLarge);
        }
        Ok(())
    }

    pub(super) fn control(&mut self, call: &Call) -> Result<Option<Value>, Error> {
        self.expire_job(Instant::now());
        self.check_request(call)?;
        let result =
            match call.tool() {
                Tool::StageChunk {
                    index,
                    operations,
                    preview,
                } => {
                    let (_, request) = call.edit().ok_or(Error::Invalid)?;
                    if *index == 0
                        && self.job.as_ref().is_none_or(|j| {
                            j.request != request && matches!(j.state, State::Done(_))
                        })
                    {
                        self.reserved.insert(request);
                        self.job = Some(Job {
                            id: Uuid::new_v4(),
                            request,
                            preview: *preview,
                            started: Instant::now(),
                            chunks: vec![],
                            sent: vec![],
                            replies: vec![],
                            state: State::Staging,
                        });
                    }
                    let j = self.job.as_mut().ok_or(Error::Stale)?;
                    if j.request != request {
                        return Err(Error::Busy);
                    }
                    if j.preview != *preview || !matches!(j.state, State::Staging) {
                        return Err(Error::Reused);
                    }
                    if *index == j.chunks.len() {
                        if j.count() + operations.len() > MAX_OPERATIONS {
                            return Err(Error::TooLarge);
                        }
                        j.chunks.push(operations.clone());
                        j.sent.extend_from_slice(call.sent());
                    } else if j.chunks.get(*index) != Some(operations) {
                        return Err(Error::Reused);
                    }
                    j.status()
                }
                Tool::JobStatus { job } | Tool::CancelJob { job } | Tool::JobResult { job } => {
                    let j = self
                        .job
                        .as_mut()
                        .filter(|j| j.id == *job)
                        .ok_or(Error::Stale)?;
                    if matches!(call.tool(), Tool::JobResult { .. }) {
                        return match &j.state {
                            State::Done(value) => value.clone().map(Some),
                            _ => Err(Error::Busy),
                        };
                    }
                    if matches!(call.tool(), Tool::CancelJob { .. }) {
                        j.cancel();
                    }
                    j.status()
                }
                Tool::FinalizeBatch {
                    job,
                    chunks,
                    preview,
                    replies,
                } => {
                    let j = self
                        .job
                        .as_ref()
                        .filter(|j| j.id == *job)
                        .ok_or(Error::Stale)?;
                    if j.preview != *preview
                        || j.chunks.len() != *chunks
                        || call.edit().map(|e| e.1) != Some(j.request)
                    {
                        return Err(Error::Reused);
                    }
                    if matches!(j.state, State::Staging) {
                        return Ok(None);
                    }
                    if j.replies != *replies {
                        return Err(Error::Reused);
                    }
                    j.status()
                }
                _ => {
                    if self.job.as_ref().is_some_and(|j| {
                        !matches!(j.state, State::Done(_)) && call.edit().is_some()
                    }) {
                        return Err(Error::Busy);
                    }
                    return Ok(None);
                }
            };
        Ok(Some(json!({"grant":self.id,"result":result})))
    }
    pub(super) fn prepare(
        &mut self,
        call: &Call,
    ) -> Result<(Tool, BTreeMap<Uuid, GeometryKey>), Error> {
        let mut tool = if let Tool::FinalizeBatch {
            preview, replies, ..
        } = call.tool()
        {
            let j = self.job.as_ref().ok_or(Error::Stale)?;
            Tool::Batch {
                preview: *preview,
                operations: j.chunks.iter().flatten().cloned().collect(),
                replies: replies.clone(),
            }
        } else {
            call.tool().clone()
        };
        let keys = if let Tool::Batch {
            operations,
            replies,
            ..
        } = &mut tool
        {
            let bound = self.scope.bind(operations);
            // No other chunk can mend these operations, so the job ends and the next one can start.
            if let (Err(error), Tool::FinalizeBatch { .. }, Some(job)) =
                (&bound, call.tool(), &mut self.job)
            {
                job.replies = std::mem::take(replies);
                job.state = State::Done(Err(error.clone()));
            }
            let keys = bound?;
            self.reserved.insert(call.edit().ok_or(Error::Invalid)?.1);
            keys
        } else {
            BTreeMap::new()
        };
        if matches!(call.tool(), Tool::FinalizeBatch { .. }) {
            let job = self.job.as_mut().ok_or(Error::Stale)?;
            job.state = State::Running;
            job.replies = tool.replies().to_vec();
        }
        Ok((tool, keys))
    }
    /// The operations of `call`, or of the job it finalizes, as the client sent them.
    pub(super) fn sent(&self, call: &Call) -> Vec<Value> {
        match (call.tool(), &self.job) {
            (Tool::FinalizeBatch { .. }, Some(job)) => job.sent.clone(),
            _ => call.sent().to_vec(),
        }
    }
    pub(super) fn has_job(&self, id: Uuid) -> bool {
        let job = self.job.as_ref();
        job.is_some_and(|job| job.id == id && !job.expired(Instant::now()))
    }
    pub(super) fn running(&self, id: Uuid) -> bool {
        self.job.as_ref().is_some_and(|j| {
            j.id == id && !j.expired(Instant::now()) && matches!(j.state, State::Running)
        })
    }
    pub(super) fn complete(&mut self, id: Uuid, result: Result<Value, Error>) {
        if let Some(j) = self
            .job
            .as_mut()
            .filter(|j| j.id == id && matches!(j.state, State::Running))
        {
            j.state = State::Done(result);
        }
    }
}
