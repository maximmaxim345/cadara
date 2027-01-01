//! One bounded, explicitly finalized job per grant. No worker can publish
//! after the slot expires or is cancelled, even if the kernel finishes later.
use super::super::design::inspection::GeometryKey;
use super::{Call, Error, Grant, Tool};
use desktop_mcp::policy::{Limit, Operation, ThreadReply, MAX_OPERATIONS};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use texts::untranslated;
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
    /// The call that runs as this job because it takes long, `None` for a staged batch.
    slow: Option<Call>,
}
enum State {
    Staging,
    Running,
    Done(Result<Value, Error>),
}

/// How many operations one staged batch may hold.
fn check_operations(count: usize) -> Result<(), Error> {
    if count > MAX_OPERATIONS {
        let what = untranslated("Operations in one staged batch");
        return Err(Limit::new(what, MAX_OPERATIONS as u64, count as u64).into());
    }
    Ok(())
}

impl Job {
    pub fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) >= Duration::from_secs(300)
    }
    fn count(&self) -> usize {
        self.chunks.iter().map(Vec::len).sum()
    }
    /// Whether `call` is sent again after it became this job. A finished read is out of date.
    fn became(&self, call: &Call) -> bool {
        self.slow.as_ref() == Some(call)
            && (call.edit().is_some() || matches!(self.state, State::Running))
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
            if let (Value::Object(status), Value::Object(why)) = (&mut status, error.reply()) {
                status.extend(why);
            }
        }
        status
    }
}

pub(super) fn gone() -> Error {
    Error::Outdated(untranslated("This job is gone. A job ends five minutes after it started, when the design changes and when two later ones began. Send the call again on the current revision. An edit the job saved stays saved: snapshot with its request_id as lookup says so.").to_owned())
}

impl Grant {
    pub fn expire_job(&mut self, now: Instant) {
        self.job.take_if(|job| job.expired(now));
        self.finished.take_if(|job| job.expired(now));
    }

    /// Makes `job` the one of this grant and keeps the result of the one before for the client,
    /// which may not have asked for it yet.
    fn begin_job(&mut self, job: Job) {
        if let Some(before) = self.job.replace(job) {
            self.finished = Some(before);
        }
    }

    fn jobs(&mut self) -> impl Iterator<Item = &mut Job> {
        self.job.iter_mut().chain(&mut self.finished)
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
        let became = self.jobs().find(|job| job.became(call));
        if let Some(status) = became.map(|job| job.status()) {
            return Ok(Some(json!({"grant":self.id,"result":status})));
        }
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
                        self.begin_job(Job {
                            id: Uuid::new_v4(),
                            request,
                            preview: *preview,
                            started: Instant::now(),
                            chunks: vec![],
                            sent: vec![],
                            replies: vec![],
                            state: State::Staging,
                            slow: None,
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
                        check_operations(j.count() + operations.len())?;
                        j.chunks.push(operations.clone());
                        j.sent.extend_from_slice(call.sent());
                    } else if j.chunks.get(*index) != Some(operations) {
                        return Err(Error::Reused);
                    }
                    j.status()
                }
                Tool::JobStatus { job } | Tool::CancelJob { job } | Tool::JobResult { job } => {
                    let j = self.jobs().find(|j| j.id == *job).ok_or(Error::Stale)?;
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

    /// Goes on with the running `call` as a job, unless the grant has one already.
    pub(super) fn keep_as_job(&mut self, call: &Call, now: Instant) -> Option<Uuid> {
        self.expire_job(now);
        let busy = |job: &Job| !matches!(job.state, State::Done(_));
        // An exported file goes to the place the owner picked, not to a reply.
        if self.job.as_ref().is_some_and(busy) || matches!(call.tool(), Tool::ExportFile { .. }) {
            return None;
        }
        let (chunks, preview) = match call.tool() {
            Tool::Batch {
                operations,
                preview,
                ..
            } => (vec![operations.clone()], *preview),
            _ => (vec![], !call.tool().writes()),
        };
        let id = Uuid::new_v4();
        self.begin_job(Job {
            id,
            request: call.edit().map_or(id, |(_, request)| request),
            preview,
            started: now,
            chunks,
            sent: call.sent().to_vec(),
            replies: call.tool().replies().to_vec(),
            state: State::Running,
            slow: Some(call.clone()),
        });
        Some(id)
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
        let mut jobs = self.job.iter().chain(&self.finished);
        jobs.any(|job| job.id == id && !job.expired(Instant::now()))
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
