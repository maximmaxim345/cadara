//! The cards of assistants (`docs/specs/mcp.md`): the request of one that wants access, and what one
//! that disconnected left behind. They lie where a person who wants to join appears.
//!
//! A press answers only what was drawn: it carries the connection, the project and the access the
//! card showed, and nothing happens once any of them changed.

use super::authority::{branches::Approval, Connection, Grant, Target};
use super::{button, hint, send, words, Action, Assistants};
use crate::history_mode::HistoryMessage;
use crate::home::ActiveTab;
use crate::session_boxes::SCROLLBAR_GAP;
use crate::{App, Message};
use desktop_mcp::policy::Role;
use icara::theme::{self, TEXT_BODY, TEXT_HEADING, TEXT_ROW, TEXT_SMALL};
use iced::time::{Duration, Instant};
use iced::widget::{column, container, row, text};
use iced::{Element, Fill};
use project::{BranchId, Change, DocumentId, LogKey};
use std::collections::HashMap;
use std::path::PathBuf;
use unicode_normalization::char::is_combining_mark;
use uuid::Uuid;

/// What the card asked when one of its buttons was drawn.
#[derive(Clone, Debug)]
pub struct Question {
    /// The connection.
    id: Uuid,
    /// `None` while the person has not chosen one of several projects.
    target: Option<Target>,
    role: Role,
    /// It asked once more, for direct changes.
    confirms: bool,
}

impl Question {
    fn is(&self, other: &Self) -> bool {
        let same_target = match (&self.target, &other.target) {
            (Some(one), Some(other)) => one.reads_as(other),
            (None, None) => true,
            _ => false,
        };
        self.id == other.id
            && self.role == other.role
            && self.confirms == other.confirms
            && same_target
    }
}

/// The request on screen.
pub struct Asked {
    question: Question,
    /// The person chose the project, it is not just the only one.
    picked: bool,
    /// Its last answer did not get through.
    failed: bool,
    /// When its buttons take presses.
    ready: Instant,
    /// Something else comes first, so it doesn't show or lies under that.
    held: bool,
}

impl Asked {
    fn new(id: Uuid, settles: Duration) -> Self {
        Self {
            question: Question {
                id,
                target: None,
                // Its changes wait for a review. Nothing is remembered from another request.
                role: Role::Own,
                confirms: false,
            },
            picked: false,
            failed: false,
            ready: Instant::now() + settles,
            held: false,
        }
    }

    fn settle(&mut self, settles: Duration) {
        self.ready = Instant::now() + settles;
    }

    fn settles(&self) -> bool {
        Instant::now() < self.ready
    }

    /// Lets go of a project that closed or is called something else, and names the only one.
    fn follow(&mut self, targets: &[Target], settles: Duration) {
        let kept = self.question.target.as_ref().is_some_and(|target| {
            (self.picked || targets.len() == 1) && targets.iter().any(|open| open.reads_as(target))
        });
        if kept {
            return;
        }
        let only = match targets {
            [only] => Some(only.clone()),
            _ => None,
        };
        if self.question.target.is_some() || only.is_some() {
            self.settle(settles);
        }
        // What it may do was chosen for the project that is gone.
        if self.question.target.is_some() {
            self.question.role = Role::Own;
        }
        self.question.target = only;
        self.question.confirms = false;
        self.picked = false;
    }
}

/// What an assistant left behind that disconnected on its own.
#[derive(Clone)]
pub struct Done {
    pub id: Uuid,
    client: Option<String>,
    path: PathBuf,
    project: String,
    /// It worked on branches of its own, not on the main one.
    own: bool,
    /// The branches it changed, never empty. The one it worked on last comes first.
    branches: Vec<Changed>,
}

/// A branch an assistant changed.
#[derive(Clone)]
struct Changed {
    id: BranchId,
    name: String,
    /// Its changes there, the last one at the end.
    writes: Vec<LogKey>,
}

/// What the button Share says of the assistants.
pub enum News {
    Quiet,
    Asks(String),
    Works(String),
    Several(usize),
    Done(String),
}

/// The characters that are neither control characters nor anything a person sees.
const fn is_blank(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{34f}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{17b4}'
            | '\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

/// The marks that would end the quotation a name stands in.
const fn ends_quotation(c: char) -> bool {
    matches!(
        c,
        '"' | '\u{ab}'
            | '\u{bb}'
            | '\u{2b9}'..'\u{2bb}'
            | '\u{2dd}'
            | '\u{2ee}'
            | '\u{5f4}'
            | '\u{201c}'..='\u{201f}'
            | '\u{2033}'
            | '\u{2036}'
            | '\u{275d}'
            | '\u{275e}'
            | '\u{2e42}'
            | '\u{3003}'
            | '\u{300c}'..='\u{300f}'
            | '\u{301d}'..='\u{301f}'
            | '\u{ff02}'
            | '\u{1f676}'..='\u{1f678}'
    )
}

/// What an assistant calls itself, in one short line. Anybody can choose any name, so nothing in it
/// may look like the words of the app around it.
fn plain_name(client: Option<&str>) -> Option<String> {
    // A pile of marks over one letter covers other lines.
    const MOST_MARKS: usize = 2;
    let mut marks = 0;
    let kept: String = client?
        .chars()
        .filter(|&c| {
            marks = if is_combining_mark(c) { marks + 1 } else { 0 };
            !is_blank(c) && !ends_quotation(c) && marks <= MOST_MARKS
        })
        .collect();
    let line = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars()
        .any(char::is_alphanumeric)
        .then(|| crate::session_boxes::short(&line))
}

/// The name of an assistant where it stands alone, like on the button Share.
fn name(client: Option<&String>) -> String {
    plain_name(client.map(String::as_str)).unwrap_or_else(|| words::assistants_unnamed().to_owned())
}

/// The name of an assistant in a sentence of the app.
fn quoted(client: Option<&String>) -> String {
    plain_name(client.map(String::as_str)).map_or_else(
        || words::assistants_unnamed().to_owned(),
        words::assistants_quoted,
    )
}

/// What the box says an assistant calls itself.
pub fn reported(client: Option<&String>) -> String {
    plain_name(client.map(String::as_str)).map_or_else(
        || words::assistants_unknown().to_owned(),
        words::assistants_reported,
    )
}

/// It waits for a person to choose the file of an export, on any of its branches.
fn asks_export(approval: &Approval) -> bool {
    let mut exports = approval.branches.iter().filter_map(|g| g.export.as_ref());
    exports.any(|export| export.destination().is_none())
}

impl Assistants {
    /// What the button Share says: who asks comes first, then who works, then who is done.
    pub fn news(&self) -> News {
        if let Some(asks) = self.first_asks() {
            return News::Asks(name(asks.client.as_ref()));
        }
        let mut works = (self.auth.connections()).filter(|c| self.auth.approval(c.id).is_some());
        match (works.next(), works.count(), self.done.first()) {
            (Some(one), 0, _) => News::Works(name(one.client.as_ref())),
            (Some(_), more, _) => News::Several(more + 1),
            (None, _, Some(done)) => News::Done(name(done.client.as_ref())),
            (None, ..) => News::Quiet,
        }
    }

    /// Who the button Share says asks, for access or for the file of an export.
    fn first_asks(&self) -> Option<&Connection> {
        let mut all = self.auth.connections();
        all.find(|c| c.asks() || self.auth.approval(c.id).is_some_and(asks_export))
    }

    /// Notes who is about to be dropped since the assistant ended the connection itself. Who was
    /// stopped or lost the access is gone from the list already.
    pub(super) fn note_done(&mut self) {
        let Some(listener) = &self.listener else {
            return;
        };
        let gone = (self.auth.connections()).filter(|c| !listener.is_live(c.id));
        let done = gone.filter_map(|c| {
            let approval = self.auth.approval(c.id)?;
            let mut wrote: Vec<_> = approval.branches.iter().filter(|g| g.wrote()).collect();
            let current = approval.current().map(|grant| grant.target.branch);
            wrote.sort_by_key(|grant| Some(grant.target.branch) != current);
            let first = wrote.first()?;
            let branches = wrote.iter().map(|grant| Changed {
                id: grant.target.branch,
                name: grant.target.branch_name.clone(),
                writes: grant.writes.clone(),
            });
            Some(Done {
                id: c.id,
                client: c.client.clone(),
                path: first.target.path.clone(),
                project: first.target.name.clone(),
                own: first.role == Role::Own,
                branches: branches.collect(),
            })
        });
        let done: Vec<_> = done.collect();
        self.done.extend(done);
    }

    /// Shows the request of the connection `id` next, unfolded.
    pub(super) fn show_request(&mut self, id: Uuid, settles: Duration) {
        self.folded = false;
        if !self.waiting().contains(&id) {
            return;
        }
        self.quiet = false;
        if self.asked.as_ref().is_none_or(|a| a.question.id != id) {
            self.asked = Some(Asked::new(id, settles));
        }
    }

    /// Shows the request after the one on screen.
    pub(super) fn next_request(&mut self, settles: Duration) {
        let waiting = self.waiting();
        let shown = self.asked.as_ref().map(|asked| asked.question.id);
        let at = waiting.iter().position(|id| Some(*id) == shown);
        let next = at.map_or(0, |at| (at + 1) % waiting.len());
        if let Some(id) = waiting.get(next) {
            self.show_request(*id, settles);
        }
    }

    /// Those who wait for access, the first who asked first.
    fn waiting(&self) -> Vec<Uuid> {
        let asks = self.auth.connections().filter(|c| c.asks());
        asks.map(|c| c.id).collect()
    }

    /// The person chose what the request `question` may do, or with a `target` where.
    pub(super) fn choose(&mut self, question: &Question, target: Option<Target>, role: Role) {
        let asked = self.asked.as_mut();
        let Some(asked) = asked.filter(|asked| asked.question.is(question)) else {
            return;
        };
        if target.is_some() {
            asked.question.target = target;
            asked.picked = true;
        }
        asked.question.role = role;
        asked.failed = false;
    }

    /// Goes back from the question about direct changes.
    pub(super) fn back(&mut self, settles: Duration) {
        if let Some(asked) = &mut self.asked {
            asked.question.confirms = false;
            asked.settle(settles);
        }
    }

    /// The connection of the request on screen, when a press on it answers `question`.
    pub(super) fn answered(&self, question: &Question) -> Option<Uuid> {
        let asked = self.asked.as_ref()?;
        (!asked.settles() && asked.question.is(question)).then_some(asked.question.id)
    }

    pub(super) fn dismiss(&mut self, id: Uuid) {
        self.done.retain(|done| done.id != id);
    }
}

impl App {
    /// Shows the first request once the one on screen is answered or gone, and keeps to the
    /// projects that are open.
    pub(super) fn sync_assistant_request(&self, state: &mut Assistants) {
        let settles = self.boxes.settle_time();
        let waiting = state.waiting();
        let shown = state.asked.as_ref().map(|asked| asked.question.id);
        if shown.is_none_or(|id| !waiting.contains(&id)) {
            state.asked = waiting.first().map(|id| Asked::new(*id, settles));
            state.folded = false;
        }
        let Some(asked) = &mut state.asked else {
            return;
        };
        asked.follow(&self.assistant_targets(), settles);
        // The second press of a double click on what lay over it would answer it.
        let held = state.quiet || self.boxes.asks() || self.holds_request(state.shown);
        if std::mem::replace(&mut asked.held, held) || held {
            asked.settle(settles);
        }
    }

    /// Whether a request stays off the screen: it would cover why something failed, and with the
    /// box of the assistants open, `box_shown`, the buttons there that stop them.
    fn holds_request(&self, box_shown: bool) -> bool {
        box_shown || self.shows_failure()
    }

    /// Opens the request the button Share tells of, `false` when a press there opens the menu.
    pub(crate) fn open_quiet_request(&mut self) -> bool {
        let state = &self.assistants;
        let held = self.boxes.asks() || self.holds_request(state.shown);
        let asks = state.first_asks().filter(|c| c.asks()).map(|c| c.id);
        let Some(id) = asks.filter(|_| state.quiet && !held) else {
            return false;
        };
        let settles = self.boxes.settle_time();
        self.assistants.show_request(id, settles);
        true
    }

    /// Does what the button at the bottom right of the request does.
    pub(super) fn let_assistant_in(&mut self, state: &mut Assistants, question: &Question) {
        let settles = self.boxes.settle_time();
        let Some(id) = state.answered(question) else {
            return;
        };
        let (Some(listener), Some(target), Some(asked)) =
            (&state.listener, &question.target, &mut state.asked)
        else {
            return;
        };
        let let_in = if question.confirms {
            self.confirm_assistant_main(&mut state.auth, listener, id, target)
        } else if question.role == Role::Main {
            asked.question.confirms = true;
            asked.failed = false;
            asked.settle(settles);
            return;
        } else {
            self.approve_assistant(&mut state.auth, listener, id, target, question.role)
        };
        if let_in.is_ok() {
            state.asked = None;
        } else {
            asked.question.confirms = false;
            asked.failed = true;
            asked.settle(settles);
        }
    }

    /// Opens History where the assistant that is done changed something.
    pub(super) fn see_assistant_changes(&mut self, id: Uuid) {
        let done = self.assistants.done.iter().find(|done| done.id == id);
        let Some(done) = done.cloned() else {
            return;
        };
        if !self.ensure_open(&done.path) {
            self.assistants.dismiss(id);
            return;
        }
        let changed = self.first_left(&done);
        if let Some(document) = changed.and_then(|c| self.changed_document(&done.path, c)) {
            self.open_tab(&done.path, document);
        }
        if !self.show_document_of(&done.path) {
            self.assistants.dismiss(id);
            return;
        }
        self.update_history(HistoryMessage::Open);
        if self.shown_history().is_none() {
            // A notice says why, and the card comes back once History can open.
            return;
        }
        if let Some(changed) = changed.filter(|_| done.own) {
            self.update_history(HistoryMessage::Branch(changed.id));
        }
        self.assistants.dismiss(id);
    }

    /// The first branch `done` changed that is not deleted by now. The others are in the list of
    /// History beside it.
    fn first_left<'a>(&self, done: &'a Done) -> Option<&'a Changed> {
        let (project, _) = self.project_of(&done.path)?;
        let listed = project.branches(&self.reg).unwrap_or_default();
        let mut all = done.branches.iter();
        all.find(|changed| listed.iter().any(|b| b.id == changed.id))
    }

    /// The document on screen when it was changed there, else the one changed last. Only those of
    /// the open branch have a tab, so one that the assistant made is left out until it is merged.
    fn changed_document(&self, path: &std::path::Path, changed: &Changed) -> Option<DocumentId> {
        let (project, open) = self.project_of(path)?;
        let view = project.create_view_at(&self.reg, changed.id, u64::MAX);
        let view = view.ok()?;
        // The log is in the order entries came in, and one of the person can come before an older one.
        let log: HashMap<_, _> = project.log().iter().map(|e| (e.key(), e)).collect();
        let entries = changed.writes.iter().rev();
        let documents: Vec<_> = entries
            .filter_map(|key| log.get(key))
            .flat_map(|entry| entry.changes().iter().rev())
            .filter_map(|change| match change {
                Change::RenameDocument { id, .. } | Change::MoveDocument { id, .. } => Some(*id),
                Change::EnsureData { id, .. }
                | Change::CreateData { id, .. }
                | Change::Transaction { id, .. } => view.owner_of(*id),
                _ => None,
            })
            .filter(|document| open.open_document(*document).is_some())
            .collect();
        let on_screen = self.on_screen().filter(|(at, ..)| at == path);
        let shown = on_screen.map(|(_, document, ..)| document);
        let shown = shown.filter(|document| documents.contains(document));
        shown.or_else(|| documents.first().copied())
    }

    /// Brings a document of the project at `path` on screen, best the one that is, `false` when
    /// there is none.
    fn show_document_of(&mut self, path: &std::path::Path) -> bool {
        let shown = self.active_tab == ActiveTab::Document
            && self.tab().is_some_and(|tab| tab.path == path);
        if shown {
            return true;
        }
        if let Some(tab) = self.tabs.iter().find(|tab| tab.path == path) {
            let (document, data) = (tab.document, tab.data);
            self.open_data(path, document, data);
            return true;
        }
        let view = self.project_view_of(path);
        let first = view.and_then(|view| {
            let named = view.documents().map(|document| {
                let id = project::DocumentId::from(document);
                let name = view.open_document(id).map(|d| d.name().into_owned());
                (name, id)
            });
            named.min_by(|a, b| a.0.cmp(&b.0))
        });
        let Some((_, document)) = first else {
            self.show_notice(words::assistants_first_document().into());
            return false;
        };
        self.open_tab(path, document);
        true
    }

    /// Whether nothing is open or under way that a card which can wait would disturb.
    fn is_at_rest(&self) -> bool {
        if self.boxes.is_open()
            || self.settings.is_some()
            || self.share_open
            || self.tab_strip.switcher
            || self.tab_strip.menu.is_some()
            || self.copy_dialog.is_some()
            || self.shows_file_error()
            || self.page().dims()
        {
            return false;
        }
        if self.active_tab == ActiveTab::Projects {
            let home = &self.home;
            return home.menu.is_none()
                && home.draft.is_none()
                && !home.recent_open
                && !home.search_open
                && home.drag.is_none()
                && home.project_drag.is_none()
                && home.confirm_delete.is_none()
                && home.confirm_delete_project.is_none()
                && home.confirm_delete_collection.is_none();
        }
        self.dialog_shown.is_none()
            && !self.modal_shown
            && self.gallery.is_none()
            && self.tool_search.is_none()
            && self.branch_dialog.is_none()
            && self.shown_history().is_none()
            // A sketch, or a part edited in its assembly.
            && self.history_blocked().is_none()
            && self.lessons.shown.is_none()
            && !self.goals.is_open()
            && self
                .tab()
                .is_none_or(|tab| tab.menu.is_none() && tab.doc_rename.is_none())
    }

    /// The card over every page: a request, else once nothing else goes on, who is done.
    pub(crate) fn assistant_card(&self) -> Option<Element<'_, Message>> {
        self.assistant_request().or_else(|| {
            let done = self.assistants.done.first()?;
            self.is_at_rest().then(|| self.done_card(done))
        })
    }

    fn assistant_request(&self) -> Option<Element<'_, Message>> {
        let state = &self.assistants;
        if state.quiet || self.holds_request(state.shown) {
            return None;
        }
        let asked = state.asked.as_ref()?;
        let question = &asked.question;
        let mut all = state.auth.connections();
        let connection = all.find(|c| c.id == question.id)?;
        let name = quoted(connection.client.as_ref());
        let title = question.target.as_ref().map_or_else(
            || words::assistants_wants(&name),
            |target| words::assistants_wants_project(&name, &target.name),
        );
        let content = column![text(connection.label.clone()).size(TEXT_HEADING)];
        let content = match &question.target {
            Some(target) if question.confirms => content
                .push(said(words::assistants_confirm(
                    &connection.label,
                    &target.main_name,
                    self.assistant_project_name(target),
                )))
                .push(hint(words::assistants_materials())),
            target => content
                .push(said(words::assistants_check()))
                .push(hint(words::assistants_name_hint()))
                .push(self.project_choice(question))
                .push(target.as_ref().map(|to| self.access_choice(question, to)))
                .push(hint(words::assistants_privacy())),
        };
        let waiting = state.waiting();
        let at = waiting.iter().position(|id| *id == question.id)?;
        let others = (waiting.len() > 1).then(|| {
            row![
                hint(words::assistants_request_place(at + 1, waiting.len())),
                icara::link_button(
                    words::assistants_next_request(),
                    Some(send(Action::NextRequest))
                ),
            ]
            .spacing(8)
            .align_y(iced::Center)
        });
        let failed = asked
            .failed
            .then(|| icara::status_block([icara::StatusLine::error(words::assistants_failed())]));
        let content = content.push(failed).push(others);
        let settles = asked.settles();
        let answer = |action: Action| (!settles).then_some(send(action));
        let let_in = question.target.is_some();
        let let_in = let_in.then(|| answer(Action::LetIn(question.clone())));
        let footer = if question.confirms {
            icara::dialog_footer(
                (words::assistants_back(), answer(Action::Back)),
                (words::assistants_allow(), let_in.flatten()),
            )
        } else {
            let label = if question.role == Role::Main {
                words::assistants_continue()
            } else {
                words::assistants_let_in()
            };
            icara::dialog_footer(
                (
                    words::assistants_decline(),
                    answer(Action::Decline(question.clone())),
                ),
                (label, let_in.flatten()),
            )
        };
        // Another widget around it, so a button held since before forgets that it is.
        let footer = if settles {
            iced::widget::mouse_area(footer).into()
        } else {
            footer
        };
        let small = self.page().small();
        let folded = small && state.folded;
        let content = scrolled(content);
        let panel = if small {
            let fold = send(Action::Fold(!folded));
            icara::folding_footed_panel(title, folded, fold, content, footer)
        } else {
            icara::footed_panel(title, content, footer)
        };
        Some(self.place_request(panel, folded))
    }

    /// What the assistant may do in the project `target`, with what the chosen access means.
    fn access_choice(&self, question: &Question, target: &Target) -> Element<'_, Message> {
        // Edit means the main branch, whichever one is open.
        let (main, open) = (&target.main_name, &target.branch_name);
        let edits = question.role == Role::Main;
        let about = if edits { main } else { open };
        let project = words::assistants_project(self.assistant_project_name(target), about);
        let access = column![
            said(words::assistants_may(project)).size(TEXT_SMALL),
            role_choice(question),
        ];
        let explained = match question.role {
            Role::View => words::assistants_look_explained().to_owned(),
            Role::Own => words::assistants_own_explained().to_owned(),
            Role::Main if target.branch == BranchId::main() => {
                words::assistants_edit_explained(main)
            }
            Role::Main => words::assistants_edit_explained_other(main, open),
        };
        let own = question.role == Role::Own;
        let writes = question.role != Role::View;
        let empty = own && !target.has_documents;
        let counts = || hint(words::assistants_start_count(open));
        column![access.spacing(2), said(explained)]
            .push(own.then(counts))
            .push(writes.then(|| hint(words::assistants_materials())))
            .push(empty.then(|| hint(words::assistants_first_document())))
            .spacing(10)
            .into()
    }

    /// The open projects, of which the person has to choose one.
    fn project_choice(&self, question: &Question) -> Option<Element<'_, Message>> {
        let targets = self.assistant_targets();
        if targets.is_empty() {
            return Some(hint(words::assistants_empty()).into());
        }
        if targets.len() == 1 {
            return None;
        }
        let rows = targets.into_iter().map(|target| {
            let label = words::assistants_project(
                self.assistant_project_name(&target),
                &target.branch_name,
            );
            let on = (question.target.as_ref()).is_some_and(|chosen| chosen.reads_as(&target));
            let words = text(label.clone())
                .size(TEXT_BODY)
                .width(Fill)
                .wrapping(text::Wrapping::WordOrGlyph);
            icara::button(words)
                .name(label)
                .choice(on)
                .style(move |_, status| theme::button_style(status, on, 1.2, theme::RADIUS_MD))
                .padding([6, 10])
                .width(Fill)
                .on_press(send(Action::Choose(
                    question.clone(),
                    Some(target),
                    question.role,
                )))
                .into()
        });
        let label = text(words::assistants_which()).size(TEXT_SMALL);
        Some(
            column![label, iced::widget::Column::from_iter(rows).spacing(4)]
                .spacing(4)
                .into(),
        )
    }

    fn done_card<'a>(&'a self, done: &'a Done) -> Element<'a, Message> {
        let title = words::assistants_is_done(quoted(done.client.as_ref()));
        let content = match done.branches.as_slice() {
            [one] if done.own => {
                column![said(words::assistants_done_own(&done.project, &one.name))]
            }
            [one] => column![said(words::assistants_done_direct(
                &one.name,
                &done.project
            ))],
            several => {
                let names = several.iter().map(|changed| said(&changed.name).into());
                column![
                    said(words::assistants_done_several(&done.project, several.len())),
                    iced::widget::Column::from_iter(names).spacing(4),
                ]
            }
        };
        let content = scrolled(content);
        let footer = icara::dialog_footer(
            (
                words::assistants_later(),
                Some(send(Action::Later(done.id))),
            ),
            (
                words::assistants_see_changes(),
                Some(send(Action::SeeChanges(done.id))),
            ),
        );
        self.place_notice(icara::footed_panel(title, content, footer))
    }

    /// The lines of the menu Share for those who work or are done, and for those who ask while
    /// their card does not open by itself.
    pub(crate) fn assistant_lines(&self) -> Vec<Element<'_, Message>> {
        let state = &self.assistants;
        // Two may have the same name, and a press has to reach the one that is meant.
        let labeled = |connection: &Connection| {
            let name = name(connection.client.as_ref());
            words::assistants_labeled(name, &connection.label)
        };
        let asks = state.auth.connections();
        let asks = asks.filter(|c| state.quiet && c.asks()).map(|connection| {
            let show = button(words::assistants_show(), Action::Answer(connection.id));
            let says = words::assistants_asks_access().to_owned();
            line(labeled(connection), says, show)
        });
        let works = state.auth.connections().filter_map(|connection| {
            let approval = state.auth.approval(connection.id)?;
            let grant = approval.branches.first()?;
            let project = &grant.target.name;
            let asks = asks_export(approval);
            let says = match grant.role {
                _ if asks => words::assistants_asks_export(project),
                Role::View => words::assistants_looks_in(project),
                Role::Own if approval.branches.len() > 1 => {
                    words::assistants_works_on_several(approval.branches.len(), project)
                }
                Role::Own => words::assistants_works_in(project),
                Role::Main => words::assistants_edits_in(project),
            };
            let show = asks.then(|| button(words::assistants_show(), Action::Open));
            let stop = button(words::assistants_stop(), Action::Stop(connection.id));
            let actions = row![].push(show).push(stop).spacing(6);
            Some(line(labeled(connection), says, actions.into()))
        });
        let done = state.done.iter().map(|done| {
            line(
                name(done.client.as_ref()),
                words::assistants_done_in(&done.project),
                button(words::assistants_see_changes(), Action::SeeChanges(done.id)),
            )
        });
        asks.chain(works).chain(done).collect()
    }

    /// The card beside the lessons that leads to the box.
    pub(crate) fn assistant_lesson<'a>() -> Element<'a, Message> {
        let footer = row![
            text(words::assistants_card_mcp()).size(TEXT_SMALL),
            iced::widget::space().width(Fill),
            text(words::assistants_card_open())
                .size(TEXT_BODY)
                .font(icara::fonts::SANS_SEMIBOLD),
        ]
        .align_y(iced::Alignment::End);
        let title = words::assistants_card();
        let card = icara::card(
            icara::card_title(title),
            words::assistants_card_hint(),
            footer,
            icara::icon(icara::Icon::Assistant, 64.0, theme::INK),
            Some(send(Action::Open)),
        );
        crate::home::card_control(card, title.to_owned(), send(Action::Open), None)
    }

    /// The lines `dump` logs of the cards.
    #[cfg(debug_driver)]
    pub(crate) fn debug_assistant_dump(&self) -> Vec<String> {
        let state = &self.assistants;
        let mut lines = Vec::new();
        for connection in state.auth.connections() {
            lines.push(format!(
                "connection {} name={:?} asks={} role={:?} wrote={}",
                connection.label,
                connection.client,
                connection.asks(),
                state.auth.get(connection.id).map(|grant| grant.role),
                (state.auth.approval(connection.id))
                    .is_some_and(|approval| approval.branches.iter().any(Grant::wrote)),
            ));
        }
        if let Some(asked) = &state.asked {
            let question = &asked.question;
            lines.push(format!(
                "request project={:?} role={:?} confirms={} ready={} folded={}",
                question.target.as_ref().map(|target| &target.name),
                question.role,
                question.confirms,
                !asked.settles(),
                state.folded,
            ));
        }
        for done in &state.done {
            lines.push(format!(
                "done project={:?} branches={:?} held={}",
                done.project,
                done.branches
                    .iter()
                    .map(|changed| &changed.name)
                    .collect::<Vec<_>>(),
                !self.is_at_rest()
            ));
        }
        lines
            .into_iter()
            .map(|line| format!("debug dump assistant: {line}"))
            .collect()
    }

    /// Answers the request of `id` like a person who read it, the last step for `None`.
    #[cfg(debug_driver)]
    pub(super) fn drive_request(&mut self, state: &mut Assistants, id: Uuid, role: Option<Role>) {
        state.show_request(id, Duration::ZERO);
        self.sync_assistant_request(state);
        let Some(asked) = state.asked.as_mut().filter(|a| a.question.id == id) else {
            return;
        };
        if role.is_none() != asked.question.confirms {
            return;
        }
        asked.ready = Instant::now();
        asked.question.role = role.unwrap_or(asked.question.role);
        let question = asked.question.clone();
        self.let_assistant_in(state, &question);
    }

    /// The question of the request of `id`, which shows from now on.
    #[cfg(debug_driver)]
    pub(super) fn drive_choice(&self, state: &mut Assistants, id: Uuid, choice: Driven) {
        state.show_request(id, Duration::ZERO);
        self.sync_assistant_request(state);
        let Some(asked) = state.asked.as_ref().filter(|a| a.question.id == id) else {
            return;
        };
        let question = asked.question.clone();
        let (target, role) = match choice {
            Driven::Project(target) => (Some(target), question.role),
            Driven::Role(role) => (None, role),
        };
        state.choose(&question, target, role);
    }
}

/// What the debug driver chooses on a request.
#[cfg(debug_driver)]
#[derive(Clone, Debug)]
pub enum Driven {
    Project(Target),
    Role(Role),
}

/// Text that may hold a long name, which breaks also within a word.
fn said<'a>(words: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(words)
        .size(TEXT_BODY)
        .wrapping(text::Wrapping::WordOrGlyph)
}

/// What a card says, which scrolls where the window is too low for it, beside its bar.
fn scrolled(content: iced::widget::Column<'_, Message>) -> icara::Scrollable<'_, Message> {
    icara::scrollable(content.spacing(10).width(Fill)).spacing(SCROLLBAR_GAP)
}

/// The three kinds of access as buttons in a row.
fn role_choice<'a>(question: &Question) -> Element<'a, Message> {
    [
        (Role::View, words::assistants_look()),
        (Role::Own, words::assistants_own()),
        (Role::Main, words::assistants_edit()),
    ]
    .into_iter()
    .fold(row![], |roles, (role, label)| {
        let choose = send(Action::Choose(question.clone(), None, role));
        roles.push(icara::segment_button(
            label,
            question.role == role,
            Some(choose),
        ))
    })
    .wrap()
    .into()
}

/// An assistant in the menu Share, with what it does and a button.
fn line(name: String, says: String, action: Element<'_, Message>) -> Element<'_, Message> {
    let words = column![text(name).size(TEXT_ROW), hint(says)].spacing(2);
    let icon = icara::inline_icon(icara::Icon::Assistant, 22.0);
    container(
        row![icon, words.width(Fill), action]
            .spacing(12)
            .align_y(iced::Center),
    )
    .style(|_| container::Style {
        background: Some(iced::Background::Color(theme::HOVER_FILL)),
        border: iced::border::rounded(theme::RADIUS_SM),
        ..container::Style::default()
    })
    .padding(8)
    .into()
}
