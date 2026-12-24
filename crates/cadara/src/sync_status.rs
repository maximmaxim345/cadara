//! Where the changes of the projects in a session stand (`docs/specs/sessions.md` section 5).

use crate::history_mode::{capitalized, changed_data, done};
use crate::tabs::Tab;
use crate::App;
use iced::time::{Duration, Instant};
use project::{Change, DataId, LogEntry, LogKey, LogPayload, Project};
use session::{GuestSession, HostSession, Name, Stage};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use workspace_kit::kinds::Show;

/// How often to look while everything arrived, and while something is on its way. A look reads the
/// whole log.
const SETTLED: Duration = Duration::from_secs(1);
const ON_ITS_WAY: Duration = Duration::from_millis(200);

/// How long an exchange may take before the user reads how much waits.
const SOON: Duration = Duration::from_secs(3);

/// How many waiting changes the tip names.
const NAMED: usize = 5;

/// Where the changes of a project stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Both sides have all of it.
    UpToDate,
    /// Something is on its way.
    Syncing,
    /// This many changes of the user did not reach the host.
    Waiting(usize),
    /// There is no connection, and the host has every change of the user as far as it said.
    Offline,
}

/// The status of a project in a session.
pub struct SyncStatus {
    standing: Standing,
    /// Who it is connected to and what waits.
    tip: String,
    /// The changes the tip names, with the lines it has of them.
    named: (Vec<LogKey>, String),
    looked: Instant,
    /// The project it was made for ([`mark`]).
    mark: Mark,
    /// Since when something is on its way.
    on_its_way: Option<Instant>,
}

impl SyncStatus {
    pub fn text(&self) -> String {
        match self.standing {
            Standing::UpToDate => "Up to date".into(),
            Standing::Syncing => "Syncing".into(),
            Standing::Waiting(1) => "Saved on this device, 1 change waiting".into(),
            Standing::Waiting(n) => format!("Saved on this device, {n} changes waiting"),
            Standing::Offline => "Offline".into(),
        }
    }

    pub fn tip(&self) -> &str {
        &self.tip
    }
}

/// Changes with the log of a project and with its connection.
type Mark = (u64, usize, bool);

const fn mark(project: &Project, is_in: bool) -> Mark {
    (project.times_dropped(), project.log_len(), is_in)
}

impl App {
    /// The status of the project at `path`, while it is open and in a session.
    pub(crate) fn sync_status(&self, path: &Path) -> Option<&SyncStatus> {
        self.sessions.statuses.get(path)
    }

    /// Looks again where the changes of every project in a session stand.
    pub(crate) fn update_sync_status(&mut self) {
        let sessions = &self.sessions;
        let in_one: BTreeSet<PathBuf> = sessions.hosted().chain(sessions.taking_part()).collect();
        self.sessions
            .statuses
            .retain(|path, _| in_one.contains(path));
        for path in in_one {
            if let Some(status) = self.look_again(&path) {
                self.sessions.statuses.insert(path, status);
            }
        }
    }

    /// The status of the project at `path` unless the last one still counts.
    fn look_again(&self, path: &Path) -> Option<SyncStatus> {
        let (project, _) = self.project_of(path)?;
        let last = self.sessions.statuses.get(path);
        let guest = self.sessions.guest(path);
        let is_in = guest.is_none_or(|guest| matches!(guest.stage(), Stage::In));
        let mark = mark(project, is_in);
        let still_counts = last.is_some_and(|last| {
            let every = match last.standing {
                Standing::Syncing => ON_ITS_WAY,
                _ => SETTLED,
            };
            last.mark == mark && last.looked.elapsed() < every
        });
        if still_counts {
            return None;
        }
        let looked = Instant::now();
        let Some(guest) = guest else {
            let host = self.sessions.host(path)?;
            return Some(SyncStatus {
                standing: Standing::UpToDate,
                tip: connected_guests(host),
                named: (Vec::new(), String::new()),
                looked,
                mark,
                on_its_way: None,
            });
        };
        let waiting = waiting(guest, project);
        let is_complete = is_in && waiting.as_ref().is_some_and(Vec::is_empty) && has_all(guest);
        let waiting = waiting.unwrap_or_default();
        let on_its_way = (is_in && !is_complete)
            .then(|| last.and_then(|last| last.on_its_way).unwrap_or(looked));
        let takes_long = on_its_way.is_some_and(|since| since.elapsed() >= SOON);
        let standing = match waiting.len() {
            _ if is_complete => Standing::UpToDate,
            0 if is_in => Standing::Syncing,
            0 => Standing::Offline,
            _ if is_in && !takes_long => Standing::Syncing,
            n => Standing::Waiting(n),
        };
        let named = match last.filter(|last| last.mark == mark && last.named.0 == waiting) {
            _ if !matches!(standing, Standing::Waiting(_)) => (Vec::new(), String::new()),
            Some(last) => last.named.clone(),
            None => {
                let names = self.names(path, &waiting);
                (waiting, names)
            }
        };
        let tip = connection_text(guest) + &named.1;
        Some(SyncStatus {
            standing,
            tip,
            named,
            looked,
            mark,
            on_its_way,
        })
    }

    /// A line for each of the first of these changes of the project at `path`.
    fn names(&self, path: &Path, waiting: &[LogKey]) -> String {
        let Some((project, _)) = self.project_of(path) else {
            return String::new();
        };
        let named: BTreeSet<&LogKey> = waiting.iter().take(NAMED).collect();
        let log = project.log().iter();
        let mut entries: Vec<&LogEntry> = log.filter(|one| named.contains(&one.key())).collect();
        entries.sort_unstable_by_key(|entry| entry.key());
        let mut lines = String::from("\nWaiting:");
        for entry in entries {
            lines.push('\n');
            lines.push_str(&self.name_of(path, entry));
        }
        if waiting.len() > NAMED {
            let more = waiting.len() - NAMED;
            lines.push_str("\nand ");
            lines.push_str(&more.to_string());
            lines.push_str(" more");
        }
        lines
    }

    /// What `entry` did to the project at `path`, like the timeline of History words it.
    fn name_of(&self, path: &Path, entry: &LogEntry) -> String {
        let Some((_, view)) = self.project_of(path) else {
            return String::new();
        };
        let edit = match entry.payload() {
            LogPayload::Changes(changes) => changed_data(changes).map(|data| (data, changes)),
            _ => None,
        };
        let label = |name: String| capitalized(&done(&name));
        let Some((data, changes)) = edit else {
            return label(project::entry_label(entry, view, &self.reg));
        };
        let name = self
            .name_changes(path, data, changes)
            .unwrap_or_else(|| project::entry_label(entry, view, &self.reg));
        let document = view.owner_of(data).and_then(|id| view.open_document(id));
        match document {
            Some(document) => format!("{} · {}", document.name(), label(name)),
            None => label(name),
        }
    }

    /// What `changes` did to `data`, as the tip of Undo in its tab names it.
    fn name_changes(&self, path: &Path, data: DataId, changes: &[Change]) -> Option<String> {
        let tab = |tab: &Tab| tab.path == path && tab.data == data;
        if let Some(index) = self.tabs.iter().position(tab) {
            let (workspace, show) = self.tab_workspace_now(index)?;
            return workspace.change_name(show, changes);
        }
        let (project, view) = self.project_of(path)?;
        let cache = self.model_cache_of(path)?;
        let workspace = crate::workspaces::kinds().workspace(view, cache, data)?;
        let shown = Show {
            path,
            document: view.owner_of(data)?,
            data,
            project,
            view,
            reg: &self.reg,
            viewport: &workspace.viewport(view),
            shared: &**self.shared.get(&workspace.kind().module())?,
            thumbnails: self.thumbnails.handles(path),
            loading: false,
            shown: false,
            layout: self.page().layout(),
            in_place: None,
            read_only: None,
        };
        workspace.change_name(shown, changes)
    }
}

/// The changes of the user the host has not stored, without what is theirs alone and what it
/// refused. `None` when it never said what it has.
fn waiting(guest: &GuestSession, project: &Project) -> Option<Vec<LogKey>> {
    let waited = guest.waited(project)?;
    let keys: BTreeSet<LogKey> = waited.missing.into_iter().chain(waited.held).collect();
    if keys.is_empty() {
        return Some(Vec::new());
    }
    let log = project.log().iter();
    let mut shared: Vec<LogKey> = log
        .filter(|entry| changes_the_design(entry) && keys.contains(&entry.key()))
        .map(LogEntry::key)
        .collect();
    shared.sort_unstable();
    Some(shared)
}

const fn changes_the_design(entry: &LogEntry) -> bool {
    matches!(
        entry.payload(),
        LogPayload::Changes(_)
            | LogPayload::Undo
            | LogPayload::Redo
            | LogPayload::MergeBranch { .. }
    )
}

/// Whether everything the host has is here.
fn has_all(guest: &GuestSession) -> bool {
    let progress = guest.progress();
    progress.is_some_and(|progress| {
        let ((entries, of_entries), (files, of_files)) = (progress.entries, progress.files);
        guest.has_arrived() && entries >= of_entries && files >= of_files
    })
}

/// Who a guest is connected to, or why it is not.
fn connection_text(guest: &GuestSession) -> String {
    let host = guest.host().map_or("the host", Name::as_str);
    match guest.stage() {
        Stage::In => format!("Connected to {host}"),
        Stage::Elsewhere => format!("Another window of CADara is connected to {host}"),
        _ => format!("Not connected to {host}"),
    }
}

fn connected_guests(host: &HostSession) -> String {
    let people = host.participants();
    match people.iter().filter(|one| one.is_connected).count() {
        0 => "You host this session. Nobody is connected".into(),
        1 => "You host this session. 1 person is connected".into(),
        n => format!("You host this session. {n} people are connected"),
    }
}
