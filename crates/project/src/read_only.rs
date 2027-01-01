//! A copy of a project at a point of its log, to look at without changing the project, see
//! [`Project::read_only_at`].

use crate::history::LogKey;
use crate::oplog::{LogEntry, LogPayload};
use crate::private::Private;
use crate::replay::{Replay, Upto};
use crate::snapshots::Key;
use crate::{BranchId, ModuleRegistry, Project, ProjectView, ProjectViewError};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

/// Which per user state a copy made by [`Project::read_only_at`] holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserStateAt {
    /// The state as it is now, such as the sections and the shown and hidden steps and parts.
    Present,
    /// The state as it was right after the point.
    Point,
}

impl Project {
    /// A copy of this project right after the entry at `point`, or as it is now while `None`,
    /// holding only what the log holds: no open draft, no session and no shared data.
    ///
    /// Its log holds the entries up to `point` in key order, followed with
    /// [`UserStateAt::Present`] by the per user state entries after it and the sessions that wrote
    /// them. Changes written to the copy never reach this project: the copy has a project id of
    /// its own, so a [`crate::ChangeBuilder`] planned on one is refused by the other. A result
    /// made from a view of one holds on a view of the other while what it read is alike in both
    /// ([`crate::CacheValidator::is_cache_valid`]).
    ///
    /// Copies start from replay snapshots kept for them apart from those of views of this project,
    /// first taken from those, so stepping from one point to the next replays the entries between
    /// them and never drops the snapshots the views of this project start from.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn read_only_at(
        &self,
        reg: &ModuleRegistry,
        point: Option<LogKey>,
        user_state: UserStateAt,
    ) -> Result<Self, ProjectViewError> {
        self.read_only_on(reg, self.branch, point, user_state)
    }

    /// The same as [`Project::read_only_at`] for `branch`, which need not be the open one: the
    /// copy shows that branch.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn read_only_on(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
        point: Option<LogKey>,
        user_state: UserStateAt,
    ) -> Result<Self, ProjectViewError> {
        let key_of = |entry: &LogEntry| (entry.lamport, entry.session);
        let cut: Option<Key> = point
            .map(|point| (point.lamport, point.session))
            .or_else(|| self.log.iter().map(key_of).max());
        let mut log: Vec<LogEntry> = self
            .log
            .iter()
            .filter(|entry| cut.is_some_and(|cut| key_of(entry) <= cut))
            .cloned()
            .collect();
        log.sort_by_key(key_of);
        let replay = cut
            .map(|cut| self.replay_browsing(reg, branch, cut, Replay::clone))
            .transpose()?;
        let whole = log.len() == self.log.len();
        if user_state == UserStateAt::Present {
            let mut later: Vec<LogEntry> = self
                .log
                .iter()
                .filter(|entry| cut.is_some_and(|cut| key_of(entry) > cut))
                .filter(|entry| {
                    matches!(
                        entry.payload,
                        LogPayload::NewSession { .. } | LogPayload::UserState(_)
                    )
                })
                .cloned()
                .collect();
            later.sort_by_key(key_of);
            log.extend(later);
        }
        let private = match user_state {
            UserStateAt::Present => Private {
                copied: self.private.changes.len(),
                material_library: false,
                ..self.private.clone()
            },
            UserStateAt::Point => Private {
                access: self.private.access,
                held: self.private.held,
                ..Private::default()
            },
        };
        let mut copy = Self {
            user: self.user,
            session: None,
            name: self.name.clone(),
            branch,
            lamport_clock: self.lamport_clock,
            log,
            private,
            given_root: Some(self.root()),
            version_1_writer: self.version_1_writer,
            shared_data: HashMap::new(),
            session_data: HashMap::new(),
            attachments: Arc::clone(&self.attachments),
            unlogged: self.unlogged.clone(),
            given: self.given.clone(),
            uuid: uuid::Uuid::new_v4(),
            copy_of: Some(self.copy_of.unwrap_or(self.uuid)),
            history: Mutex::default(),
            replays: Mutex::new(replay.into_iter().collect()),
            snapshots: Mutex::default(),
            ..Self::default()
        };
        if whole {
            copy.heads.clone_from(&self.heads);
        } else {
            copy.rebuild_heads();
        }
        Ok(copy)
    }

    /// A view of `branch` right after the entry at `point`, with no session and no shared data,
    /// to compare a point with the one before it. It shares the replay snapshots kept for
    /// [`Project::read_only_at`] and costs no copy of the log.
    ///
    /// # Errors
    /// Returns an error if a module the log uses is not registered.
    pub fn view_right_after(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
        point: LogKey,
    ) -> Result<ProjectView, ProjectViewError> {
        let cut = (point.lamport, point.session);
        let state = self.replay_browsing(reg, branch, cut, |replay| replay.state.clone())?;
        Ok(self.view_of(reg, state.into_view(reg), self.user, branch))
    }

    /// What `take` takes of the replay of the log up to `cut`. It goes on from the replay it kept
    /// of a point before or of the whole log, and otherwise starts from the snapshots kept for
    /// browsing the history.
    fn replay_browsing<T>(
        &self,
        reg: &ModuleRegistry,
        branch: BranchId,
        cut: Key,
        take: impl FnOnce(&Replay) -> T,
    ) -> Result<T, ProjectViewError> {
        let key_of = |entry: &LogEntry| (entry.lamport, entry.session);
        // Its entries up to `cut` are a log of their own only in key order.
        let in_order = self.log.is_sorted_by(|a, b| key_of(a) < key_of(b));
        let upto = in_order.then(|| {
            let count = self.log.partition_point(|entry| key_of(entry) <= cut);
            &self.log[..count]
        });
        let replays = || self.replays.lock().unwrap_or_else(PoisonError::into_inner);
        let snapshots = || {
            self.snapshots
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        let before = upto.and_then(|log| {
            let mut before = replays().below(branch, log.len())?;
            before.follow(log, branch, reg).then_some((before, log))
        });
        let mut line = snapshots().take_browsing(branch, self.user, reg);
        let replay = if let Some((mut replay, log)) = before {
            line.viewed(log.len());
            replay
                .extend(log, reg, self.user, &mut line)
                .map(|()| replay)
        } else {
            self.whole_replays.fetch_add(1, Ordering::Relaxed);
            Replay::full(&self.log, reg, self.user, branch, Upto::Key(cut), &mut line)
        };
        snapshots().put_browsing(branch, self.user, line);
        let replay = replay?;
        let taken = take(&replay);
        if in_order {
            replays().browse(replay);
        }
        Ok(taken)
    }

    /// Takes over what `from`, a copy at another point, kept for the user past its first
    /// `since` entries: its per user state entries with the sessions that wrote them, what it
    /// kept beside its log since it was made, and its shared data. Its session data, where an
    /// open draft lives, stays behind.
    ///
    /// A copy holds no change of its own, so what it takes over applies after everything it holds.
    pub fn carry_view_state(&mut self, from: &Self, since: usize) {
        let carried: Vec<LogEntry> = from
            .log
            .get(since..)
            .unwrap_or_default()
            .iter()
            .filter(|entry| {
                matches!(
                    entry.payload,
                    LogPayload::NewSession { .. } | LogPayload::UserState(_)
                )
            })
            .cloned()
            .collect();
        if let Some(last) = carried.iter().map(|entry| entry.lamport).max() {
            self.lamport_clock = self.lamport_clock.max(last + 1);
        }
        self.log.extend(carried);
        self.rebuild_heads();
        let private = &from.private;
        self.private
            .changes
            .extend_from_slice(private.changes.get(private.copied..).unwrap_or_default());
        self.shared_data.clone_from(&from.shared_data);
    }
}
