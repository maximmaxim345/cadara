//! Why a revision no longer names the current state. A refusal says so in
//! the words the granted branch already shows in its History.
use super::{scope, Authority, Error, Grant};
use design_tools::commands::quoted;
use project::{BranchId, EntryDescription, EntryKind, ModuleRegistry, Project};
use serde_json::Value;
use texts::untranslated;
use uuid::Uuid;

#[derive(Clone, Copy, Debug)]
pub(super) enum Cause {
    /// An edit of this connection, whose answer carries the next revision.
    Own,
    /// Somebody else's entries from this position of the log on.
    Edit { since: usize },
    /// Stop or Build again in the app.
    Build,
    /// A file the branch uses arrived or went away.
    File,
}

pub(super) struct Expired {
    revision: Uuid,
    cause: Cause,
}

impl Grant {
    /// End the current revision and everything read under it. A second
    /// change before the next read keeps the first cause.
    pub(super) fn expire(&mut self, cause: Cause) {
        if let Some(revision) = self.read {
            self.expired = Some(Expired { revision, cause });
        }
        self.invalidate();
    }

    /// The answer to a write names the state that write left and nothing later. Without `exact`,
    /// it keeps no revision and the next edit reads first.
    pub(super) fn hand_out(&mut self, revision: Uuid, exact: bool, answer: &mut Value) {
        if exact {
            self.read = Some(revision);
        } else {
            scope::forget_revision(answer);
        }
    }

    fn why_expired(&self, revision: Uuid, host: &Project, reg: &ModuleRegistry) -> String {
        let cause = self
            .expired
            .as_ref()
            .filter(|e| e.revision == revision)
            .map(|e| e.cause);
        match cause {
            Some(Cause::Own) => untranslated("Your own last write replaced this revision. Use the revision in its answer for the next edit.").to_owned(),
            Some(Cause::Edit { since }) => self.edited_since(since, host, reg),
            Some(Cause::Build) => untranslated("A step was left out after a crash or built again in the app after this revision. Read the design again and use the new revision.").to_owned(),
            Some(Cause::File) => untranslated("A file this branch uses arrived or was removed after this revision. Read the design again and use the new revision.").to_owned(),
            None => untranslated("This revision is not the latest one of this connection. Use the revision of the last answer, or read the design again.").to_owned(),
        }
    }

    // The label and the document are what the history tool lists. Only
    // entries of the granted branch count.
    fn edited_since(&self, since: usize, host: &Project, reg: &ModuleRegistry) -> String {
        let late = host.log().get(since..).unwrap_or_default();
        let last = host.history(reg).ok().and_then(|history| {
            history
                .entries()
                .iter()
                .rev()
                .find(|entry| {
                    entry.branch == Some(self.target.branch)
                        && !entry.documents.is_empty()
                        && matches!(
                            entry.kind,
                            EntryKind::Edit { .. }
                                | EntryKind::Undo { .. }
                                | EntryKind::Redo { .. }
                        )
                        && late.iter().any(|e| e.key() == entry.key)
                })
                .map(|entry| self.describe(entry, host, reg))
        });
        let what = last.unwrap_or_else(|| untranslated("The branch changed").to_owned());
        format!(
            "{what} {}",
            untranslated("after this revision. Read the design again, check that your edit still fits and use the new revision.")
        )
    }

    fn describe(&self, entry: &EntryDescription, host: &Project, reg: &ModuleRegistry) -> String {
        let who = if entry.user == Some(host.user()) {
            untranslated("The user of the app")
        } else {
            untranslated("Somebody else")
        };
        // The label of an undo or redo says so itself.
        let did = untranslated("made the change");
        let label = quoted(&entry.label);
        let name = host
            .create_view_at(reg, self.target.branch, u64::MAX)
            .ok()
            .and_then(|view| {
                let doc = view.open_document(*entry.documents.first()?)?;
                Some(quoted(&doc.name()))
            });
        name.map_or_else(
            || format!("{who} {did} {label}"),
            |name| format!("{who} {did} {label} {} {name}", untranslated("in")),
        )
    }
}

impl Authority {
    /// Tell a caller which change used up the revision of its edit `on` a branch, or that it comes
    /// from another of its branches. Any other refusal, and a selection that expired on its own,
    /// stays as it is.
    pub fn explain(
        &self,
        channel: Uuid,
        on: Option<Uuid>,
        revision: Option<Uuid>,
        error: Error,
        host: &Project,
        reg: &ModuleRegistry,
    ) -> Error {
        let (Some(approval), Some(revision), Error::Stale) =
            (self.approval(channel), revision, &error)
        else {
            return error;
        };
        let branch = on.map_or_else(|| approval.front().target.branch, BranchId::from_uuid);
        let mut branches = approval.branches.iter();
        let Some(grant) = branches.find(|g| g.target.branch == branch) else {
            return error;
        };
        if grant.read == Some(revision) {
            return error;
        }
        let gave = |g: &&Grant| {
            g.read == Some(revision) || g.expired.as_ref().is_some_and(|e| e.revision == revision)
        };
        Error::Outdated(match approval.branches.iter().find(gave) {
            Some(other) if other.target.branch != branch => format!(
                "{} {}. {}",
                untranslated("This revision is from your branch"),
                quoted(&other.target.branch_name),
                untranslated("Name that branch in the call, or read the branch you want to edit and use its revision."),
            ),
            _ => grant.why_expired(revision, host, reg),
        })
    }
}
