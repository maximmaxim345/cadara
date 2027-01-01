//! The drafts people in a live session have open, shown to each other (`docs/specs/sessions.md`
//! section 4).
//!
//! They travel beside the project, in no log and no file. The workspace of a data says what its
//! draft holds and draws those of others. Here they are paced, bounded and named.

use crate::{App, Message};
use iced::time::{Duration, Instant};
use iced::widget::{column, container, row, text};
use iced::Length::Fill;
use project::{Access, BranchId, ChangeBuilder, DataId, LogEntry, LogKey, ModuleId};
use project::{Project, ProjectView};
use serde::{Deserialize, Serialize};
use session::Name;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Weak;
use sync::Origin;
use uuid::Uuid;
use workspace_kit::view_frame::FLOAT_MARGIN;

/// The most JSON a draft takes, sent or shown. A larger one shows nothing.
const MOST: usize = 256 * 1024;
/// How many drafts of others one data shows.
const MOST_SHOWN: usize = 8;
/// The least time between two states of a draft sent, and between two looks at those of others.
const PACE: Duration = Duration::from_millis(100);
/// How long the time between two states of a draft of [`MOST`] is, less for smaller ones.
const PACE_OF_MOST: Duration = Duration::from_secs(1);
/// How long an accepted draft stays for those its change has not reached.
const ACCEPTED_STAYS: Duration = Duration::from_secs(10);

/// How many labels a small page shows, which would else cover a phone on its side.
const LABELS_WHEN_SMALL: usize = 2;
/// Most width of the words of a label.
const LABEL_ROOM: f32 = 340.0;
/// What the rest of a label takes, the button that hides the draft and the dot.
const BUTTON_ROOM: f32 = 116.0;

/// What the slot of a data holds.
#[derive(Clone, Serialize, Deserialize)]
struct Shown {
    /// What its writer calls themselves, which nobody checks.
    by: Name,
    branch: BranchId,
    module: ModuleId,
    /// The entry that brought the draft into the project, whose readers draw it no more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    accepted: Option<LogKey>,
    draft: serde_json::Value,
}

/// [`Shown`] as its workspace reads it.
struct Read {
    by: Name,
    branch: BranchId,
    module: ModuleId,
    accepted: Option<LogKey>,
    draft: workspace::ReadDraft,
}

impl Read {
    /// `None` for one that is no draft.
    fn of(json: &str) -> Option<Self> {
        let shown: Shown = serde_json::from_str(json).ok()?;
        let draft = crate::workspaces::kinds().read_draft(shown.module, &shown.draft)?;
        Some(Self {
            by: shown.by,
            branch: shown.branch,
            module: shown.module,
            accepted: shown.accepted,
            draft,
        })
    }
}

/// The draft of one data as others see it.
struct Sent {
    /// The peer that has it.
    origin: Origin,
    /// What it was last read from.
    read: Weak<ProjectView>,
    /// `None` for one too large to show.
    shown: Option<Shown>,
    log_len: usize,
    /// When the next state may go.
    next: Instant,
    /// When it was accepted.
    accepted: Option<Instant>,
    /// Whether something newer waits for `next`.
    waits: bool,
}

/// What the drafts of others in one project were last drawn from.
#[derive(PartialEq, Eq)]
struct Drawn {
    origin: Option<Origin>,
    branch: BranchId,
    log_len: usize,
    open: BTreeSet<DataId>,
    /// How many there were, since those of a connection that ends here go without news.
    values: usize,
}

pub struct Label {
    pub id: Uuid,
    pub by: Name,
    /// Such as "Adding Extrude 1".
    pub does: Option<Name>,
    pub hidden: bool,
}

#[derive(Default)]
struct Received {
    drawn: Option<Drawn>,
    /// They changed since.
    news: bool,
    next: Option<Instant>,
    /// The values read last with the hash of their text, `None` for one that is no draft.
    read: BTreeMap<Uuid, (u64, Option<Read>)>,
    hidden: BTreeSet<Uuid>,
    labels: BTreeMap<DataId, Vec<Label>>,
}

/// The open drafts of this device and of the others in its sessions.
#[derive(Default)]
pub struct OthersDrafts {
    sent: BTreeMap<(PathBuf, DataId), Sent>,
    received: BTreeMap<PathBuf, Received>,
}

impl OthersDrafts {
    /// Those of others in the project at `path` changed.
    pub fn note_news(&mut self, path: &Path) {
        self.received.entry(path.to_path_buf()).or_default().news = true;
    }

    /// Whether something waits for its pace.
    pub fn waits(&self) -> bool {
        self.sent.values().any(|sent| sent.waits) || self.received.values().any(|one| one.news)
    }
}

/// How long after a draft of `bytes` the next state of it may go.
fn pace(bytes: usize) -> Duration {
    let share = u32::try_from(bytes / 1024).unwrap_or(u32::MAX);
    PACE.max(PACE_OF_MOST / 256 * share)
}

/// The id of what the peer `origin` has open in the data of `slot`.
fn draft_id(origin: Origin, slot: Uuid) -> Uuid {
    Uuid::new_v5(&origin.uuid(), slot.as_bytes())
}

/// Whether a draft of `data` is meant for what the project shows and its entry did not arrive yet.
fn is_open(
    project: &Project,
    view: &ProjectView,
    data: DataId,
    (branch, module, accepted): (BranchId, ModuleId, Option<LogKey>),
) -> bool {
    branch == project.current_branch()
        && view.module_of(data) == Some(module)
        && !accepted.is_some_and(|key| arrived(project, key))
}

/// Whether the entry of an accepted draft is in the log.
fn arrived(project: &Project, accepted: LogKey) -> bool {
    let mut entries = project.log().iter().rev();
    entries.any(|entry| entry.key() == accepted)
}

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl App {
    /// The data of the tabs on the project at `path` that show the present.
    fn data_in_tabs(&self, path: &Path) -> BTreeSet<DataId> {
        let tabs = self.tabs.iter();
        tabs.filter(|tab| tab.path == path && tab.history.is_none())
            .map(|tab| tab.data)
            .collect()
    }

    /// Tells the others in every session which drafts are open here.
    pub(crate) fn share_drafts(&mut self) {
        let mut sent = std::mem::take(&mut self.others_drafts.sent);
        let projects: BTreeSet<_> = self.sessions.projects().collect();
        sent.retain(|(path, _), _| projects.contains(path));
        for path in projects {
            let Some(origin) = self.sessions.peer(&path).map(sync::Peer::origin) else {
                sent.retain(|(other, _), _| *other != path);
                continue;
            };
            let mut open = self.data_in_tabs(&path);
            let may = |app: &Self| {
                let (project, _) = app.project_of(&path)?;
                Some(project.access() != Access::View)
            };
            if may(self) != Some(true) {
                open.clear();
            }
            let known = sent.keys().filter(|(other, _)| *other == path);
            let data: BTreeSet<_> = known.map(|(_, data)| *data).chain(open.clone()).collect();
            for data in data {
                let key = (path.clone(), data);
                let before = sent.remove(&key).filter(|one| one.origin == origin);
                if let Some(now) = self.share_draft(&key, origin, before, open.contains(&data)) {
                    sent.insert(key, now);
                }
            }
        }
        self.others_drafts.sent = sent;
    }

    /// Tells the others what became of the draft of one data, `None` once they show none.
    fn share_draft(
        &mut self,
        (path, data): &(PathBuf, DataId),
        origin: Origin,
        before: Option<Sent>,
        open: bool,
    ) -> Option<Sent> {
        let now = Instant::now();
        let by = self.known_person().name;
        let kinds = crate::workspaces::kinds();
        let (project, view) = self.project_of(path)?;
        if open && kinds.shares_draft(view, *data) {
            let going = before.filter(|sent| sent.accepted.is_none());
            if let Some(mut sent) = going {
                sent.waits = !std::ptr::eq(sent.read.as_ptr(), std::sync::Arc::as_ptr(view));
                if !sent.waits || now < sent.next {
                    return Some(sent);
                }
                sent.waits = false;
                return self.send_draft(path, *data, origin, by, Some(sent));
            }
            return self.send_draft(path, *data, origin, by, None);
        }
        let mut sent = before?;
        if let Some(at) = sent.accepted {
            if at.elapsed() < ACCEPTED_STAYS {
                return Some(sent);
            }
        } else {
            // One that got here since is older than all of these, or known to who reads it.
            let session = project.current_session();
            let since = project.log().get(sent.log_len..).unwrap_or_default();
            let own = since.iter().rev().map(LogEntry::key);
            let own = own.into_iter().find(|key| Some(key.session) == session);
            if let (Some(key), Some(shown)) = (own, &mut sent.shown) {
                shown.accepted = Some(key);
                sent.accepted = Some(now);
                sent.waits = false;
                let shown = serde_json::to_value(shown).ok()?;
                let peer = self.sessions.peer_mut(path)?;
                if peer.set_unsaved(data.uuid(), &shown).is_ok() {
                    return Some(sent);
                }
            }
        }
        self.sessions.peer_mut(path)?.clear_unsaved(data.uuid());
        None
    }

    /// Sends the open draft of `data` as it stands, unless the others have it.
    fn send_draft(
        &mut self,
        path: &Path,
        data: DataId,
        origin: Origin,
        by: Name,
        before: Option<Sent>,
    ) -> Option<Sent> {
        let (project, view) = self.project_of(path)?;
        let draft = crate::workspaces::kinds().shared_draft(view, data);
        let shown = draft.and_then(|draft| {
            Some(Shown {
                by,
                branch: project.current_branch(),
                module: view.module_of(data)?,
                accepted: None,
                draft,
            })
        });
        let had = before.and_then(|sent| sent.shown);
        let (read, log_len) = (std::sync::Arc::downgrade(view), project.log_len());
        let same = |a: &Shown, b: &Shown| {
            a.draft == b.draft && a.by == b.by && a.branch == b.branch && a.module == b.module
        };
        let is_same = matches!((&had, &shown), (Some(a), Some(b)) if same(a, b));
        let mut sent = Sent {
            origin,
            read,
            shown,
            log_len,
            next: Instant::now() + PACE,
            accepted: None,
            waits: false,
        };
        if is_same {
            return Some(sent);
        }
        let value = sent.shown.as_ref();
        let value = value.and_then(|shown| serde_json::to_value(shown).ok());
        let bytes = value.as_ref().map_or(0, |value| value.to_string().len());
        let peer = self.sessions.peer_mut(path)?;
        let went = value.filter(|_| bytes <= MOST);
        let went = went.is_some_and(|value| peer.set_unsaved(data.uuid(), &value).is_ok());
        if !went {
            sent.shown = None;
            if had.is_some() {
                peer.clear_unsaved(data.uuid());
            }
        }
        sent.next = Instant::now() + pace(bytes);
        Some(sent)
    }

    /// Draws the drafts of others in the tabs of the data they are in.
    pub(crate) fn show_others_drafts(&mut self) {
        let mut received = std::mem::take(&mut self.others_drafts.received);
        for path in self.sessions.projects() {
            received.entry(path).or_default();
        }
        received.retain(|path, received| self.show_drafts_in(path, received));
        self.others_drafts.received = received;
    }

    /// Whether the project at `path` still has a session.
    fn show_drafts_in(&mut self, path: &Path, received: &mut Received) -> bool {
        let Some((project, view)) = self.project_of(path) else {
            return false;
        };
        let peer = self.sessions.peer(path);
        let origin = peer.map(sync::Peer::origin);
        let drawn = Drawn {
            origin,
            values: peer.map_or(0, |peer| peer.unsaved().count()),
            branch: project.current_branch(),
            log_len: project.log_len(),
            open: self.data_in_tabs(path),
        };
        let now = Instant::now();
        let is_due = received.next.is_none_or(|next| now >= next);
        if received.drawn.as_ref() == Some(&drawn) && !(received.news && is_due) {
            return true;
        }
        received.news = false;
        received.next = Some(now + PACE);
        let drafts = self.drafts_of_others(path, &drawn, received);
        let kinds = crate::workspaces::kinds();
        let mut changes = ChangeBuilder::from(view.as_ref());
        // Those in a tab that closed go too.
        let mut data = drawn.open.clone();
        data.extend(received.labels.keys());
        received.labels.clear();
        for data in data {
            let drafts = drafts.get(&data).map_or(&[][..], Vec::as_slice);
            let (names, drafts): (Vec<_>, Vec<_>) = drafts.iter().cloned().unzip();
            let does = kinds.show_drafts(view, data, &drafts, &mut changes);
            let labels = does.into_iter().filter_map(|(id, does)| {
                let at = drafts.iter().position(|draft| draft.id == id)?;
                Some(Label {
                    id,
                    by: names[at].clone(),
                    does: Name::try_from(does.chars().take(60).collect::<String>()).ok(),
                    hidden: drafts[at].hidden,
                })
            });
            let labels: Vec<_> = labels.collect();
            if !labels.is_empty() {
                received.labels.insert(data, labels);
            }
        }
        // The next draft of somebody whose last one was hidden shows. One of a closed tab or
        // another branch is still open, so it stays hidden.
        let open = self.sessions.peer(path).into_iter();
        let open: BTreeSet<_> = open
            .flat_map(sync::Peer::unsaved)
            .map(|one| draft_id(one.origin, one.slot))
            .collect();
        received.hidden.retain(|id| open.contains(id));
        received.drawn = Some(drawn);
        if !changes.is_empty() {
            let reg = self.reg.clone();
            if let Some((project, view, _)) = self.open_project_mut(path) {
                let applied = project.apply_changes(changes, &reg);
                let shown = applied.map(|()| project.create_view(&reg));
                match shown {
                    Ok(Ok(shown)) => *view = std::sync::Arc::new(shown),
                    Ok(Err(e)) => log::error!("drawing the drafts of others failed: {e}"),
                    Err(e) => log::error!("drawing the drafts of others failed: {e}"),
                }
            }
        }
        origin.is_some()
    }

    /// The drafts of others for the data of the open tabs that are meant for what they show.
    fn drafts_of_others(
        &self,
        path: &Path,
        drawn: &Drawn,
        received: &mut Received,
    ) -> BTreeMap<DataId, Vec<(Name, workspace::OthersDraft)>> {
        let mut drafts: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut read = std::mem::take(&mut received.read);
        let (Some(peer), Some((project, view))) = (self.sessions.peer(path), self.project_of(path))
        else {
            return drafts;
        };
        for one in peer.unsaved() {
            let data = DataId::from_uuid(one.slot);
            if !drawn.open.contains(&data) || one.json.len() > MOST {
                continue;
            }
            let of_data = drafts.entry(data).or_default();
            if of_data.len() == MOST_SHOWN {
                continue;
            }
            let id = draft_id(one.origin, one.slot);
            let hash = hash(one.json);
            let before = read.remove(&id);
            let was_accepted = (before.iter().filter_map(|(_, read)| read.as_ref()))
                .any(|read| read.accepted.is_some());
            let known = before.filter(|(known, _)| *known == hash);
            let known = known.unwrap_or_else(|| (hash, Read::of(one.json)));
            let (_, shown) = received.read.entry(id).insert_entry(known).into_mut();
            let Some(shown) = shown else {
                continue;
            };
            if was_accepted && shown.accepted.is_none() {
                // The next draft came before the change of the last one.
                received.hidden.remove(&id);
            }
            if shown.accepted.is_some_and(|key| arrived(project, key)) {
                // The next draft can replace this one without an empty slot in between.
                received.hidden.remove(&id);
                continue;
            }
            if !is_open(
                project,
                view,
                data,
                (shown.branch, shown.module, shown.accepted),
            ) {
                continue;
            }
            let draft = workspace::OthersDraft {
                id,
                draft: shown.draft.clone(),
                hidden: received.hidden.contains(&id),
            };
            of_data.push((shown.by.clone(), draft));
        }
        drafts
    }

    /// Whether somebody else has a draft of one of `data` open, also one hidden here or too large
    /// to show.
    pub(crate) fn others_have_draft_in(&self, path: &Path, data: &BTreeSet<DataId>) -> bool {
        let (Some(peer), Some((project, view))) = (self.sessions.peer(path), self.project_of(path))
        else {
            return false;
        };
        let open = |one: sync::Unsaved<'_>| {
            let at = DataId::from_uuid(one.slot);
            data.contains(&at)
                && serde_json::from_str::<Shown>(one.json).is_ok_and(|shown| {
                    is_open(
                        project,
                        view,
                        at,
                        (shown.branch, shown.module, shown.accepted),
                    )
                })
        };
        peer.unsaved().any(open)
    }

    pub(crate) fn toggle_others_draft(&mut self, id: Uuid) {
        let Some(path) = self.tab().map(|tab| tab.path.clone()) else {
            return;
        };
        if let Some(received) = self.others_drafts.received.get_mut(&path) {
            if !received.hidden.remove(&id) {
                received.hidden.insert(id);
            }
            received.drawn = None;
        }
        self.show_others_drafts();
    }

    /// The drafts of others in the tab on screen, none in History.
    pub(crate) fn others_draft_labels(&self) -> &[Label] {
        let tab = self.tab().filter(|tab| tab.history.is_none());
        let labels = tab.and_then(|tab| {
            let received = self.others_drafts.received.get(&tab.path)?;
            received.labels.get(&tab.data)
        });
        labels.map_or(&[], Vec::as_slice)
    }

    /// Who draws in the tab on screen and what, at the top right of the view.
    pub(crate) fn others_drafts_layer(
        &self,
        page: crate::layout::Page,
        dialog: Option<workspace::DialogPlace>,
    ) -> Option<iced::Element<'_, Message>> {
        let labels = self.others_draft_labels();
        if labels.is_empty() {
            return None;
        }
        let [r, g, b, a] = modeling_workspace::viewport::OTHERS_EDGE_COLOR;
        let right = page.layout().cube + FLOAT_MARGIN;
        let sheet = match dialog {
            Some(workspace::DialogPlace::Side { width, .. }) => width,
            _ => 0.0,
        };
        let room = page.window.width - sheet - right - FLOAT_MARGIN - BUTTON_ROOM;
        let room = room.min(LABEL_ROOM);
        let shown = if page.small() {
            LABELS_WHEN_SMALL
        } else {
            MOST_SHOWN
        };
        let more = labels.len().saturating_sub(shown);
        let more = (more > 0).then(|| {
            let more = text(format!("{more} more"))
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DIMMED_INK);
            container(more)
                .padding([2, 10])
                .style(icara::theme::panel_style)
                .into()
        });
        let labels = labels.iter().take(shown).map(|label| {
            let by = format!("{}'s draft", label.by.as_str());
            let size = icara::theme::TEXT_SMALL;
            let says: iced::Element<'_, _> = match &label.does {
                // The name of somebody may take all the width of a phone.
                Some(does) if page.small() => column![
                    icara::ellipsized(by, size, room),
                    icara::ellipsized(does.as_str(), size, room),
                ]
                .into(),
                Some(does) => {
                    let says = format!("{by}, {}", does.as_str());
                    icara::ellipsized_lines(says, size, 2)
                }
                None => icara::ellipsized(by, size, room),
            };
            let button = if label.hidden {
                "Show draft"
            } else {
                "Hide draft"
            };
            let line = row![
                text("●").size(icara::theme::TEXT_SMALL).color([r, g, b, a]),
                container(says).max_width(room),
                icara::link_button(button, Some(Message::ToggleOthersDraft(label.id))),
            ];
            icara::shield(
                container(line.spacing(6).align_y(iced::Alignment::Center))
                    .padding(iced::Padding::from([2, 4]).left(10))
                    .style(icara::theme::panel_style),
            )
        });
        let labels = column(labels.chain(more))
            .spacing(6)
            .align_x(iced::Alignment::End);
        let below_chip = matches!(dialog, Some(workspace::DialogPlace::Chip { .. }));
        let top = if below_chip {
            page.top() + icara::floating::FLOATING_HEIGHT + 8.0
        } else {
            page.top()
        };
        let layer = container(labels).align_right(Fill).padding(iced::Padding {
            top,
            right,
            left: FLOAT_MARGIN,
            ..iced::Padding::ZERO
        });
        Some(self.page_part(icara::focus::Part::View, layer))
    }
}
