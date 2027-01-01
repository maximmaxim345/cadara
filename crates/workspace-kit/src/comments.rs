//! Comments pinned to the model (`docs/specs/comments.md`): the card of a thread, its pin in the
//! view and the Comments panel, for every workspace that shows a built model.
//!
//! A workspace keeps one [`Comments`] per tab and one [`CommentSession`] for all its tabs. It
//! says what the selection pins to, looks the pins up in its model and hands both over.

mod card;
#[cfg(debug_driver)]
mod debug;
mod panel;
mod pins;

use crate::words;
use annotations::{AnnotationsChange, Comment, OtherAnswer, Pin, PinState, Target, Thread};
use icara::text_area::{TextAreaChange, TextAreaContent};
use joining::Name;
use modeling_module::topo::name::{SubshapeKind, TopoRef};
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{BranchId, DataId, UserId};
use std::collections::HashMap;
use uuid::Uuid;
use workspace::{Context, Request, Typed, ViewContext};

pub use panel::count_mark;
pub use pins::Sight;

/// Why no pick can go to a comment while Section or Measure takes them.
#[must_use]
pub fn analysis_tip() -> &'static str {
    words::kit_comment_blocked()
}

/// Stands for the thread of a comment that is not posted yet.
const UNPOSTED: Uuid = Uuid::nil();
/// The text field of the open card.
pub const FIELD: &str = "comment-text";
/// The comments of a floating card, which scroll once they are tall.
const WRITTEN: &str = "comments-written";

/// What a text field writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Field {
    /// The first comment of a new thread.
    New,
    Answer(Uuid),
    /// The new text of a comment of a thread.
    Edit(Uuid, Uuid),
}

/// What the comments of every tab of a workspace share.
#[derive(Debug, Default)]
pub struct CommentSession {
    collapsed: bool,
    pins_hidden: bool,
    resolved_shown: bool,
    filter: ThreadFilter,
    /// Text not posted yet, which outlives its card and its tab.
    texts: HashMap<(DataId, Field), TextAreaContent>,
    /// Where the unposted new comment of each data goes.
    places: HashMap<DataId, Pin>,
}

/// Which threads show, in the panel and as pins.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThreadFilter {
    #[default]
    All,
    /// Those the user wrote in.
    Mine,
}

/// The part of a workspace's shared state that holds its [`CommentSession`].
pub trait SharesComments {
    fn comments(&self) -> &CommentSession;
    fn comments_mut(&mut self) -> &mut CommentSession;
}

/// What the open card shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Card {
    New,
    Thread(Uuid),
}

/// What a workspace says about the comments on its open card.
#[derive(Clone, Copy)]
pub struct CardHelp<'h> {
    /// What a pin sits on.
    pub named: &'h dyn Fn(&Pin) -> String,
    /// Why no pick in the view can go to a comment now.
    pub no_pick: Option<&'static str>,
}

/// What the next pick in the view is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiting {
    New,
    /// The thread it pins again.
    Again(Uuid),
}

/// The comments of one tab.
#[derive(Debug, Default)]
pub struct Comments {
    card: Option<Card>,
    waiting: Option<Waiting>,
    /// The comment being edited in the open card.
    editing: Option<Uuid>,
    /// The comment whose menu is open in the card.
    menu: Option<Uuid>,
    /// The comment waiting for the confirmation to delete it.
    deleting: Option<Uuid>,
    /// The size the floating card got.
    card_size: iced::Size,
    states: HashMap<Uuid, PinState>,
    /// The finished model the pins are looked up in is there.
    model_ready: bool,
    names: HashMap<UserId, Name>,
    /// The project view `names` were read from.
    named: std::sync::Weak<project::ProjectView>,
    /// The answers other branches hold to each thread that has some, with the names of the branches.
    elsewhere: HashMap<Uuid, Vec<(OtherAnswer, String)>>,
    /// How much of the log `elsewhere` was read from.
    elsewhere_read: usize,
    sight: Sight,
}

#[derive(Debug, Clone)]
pub enum CommentMessage {
    /// Comments on the selection, else waits for a pick, which the workspace handles.
    Tool,
    /// Comments on the whole document.
    Whole,
    Open(Uuid),
    /// A press on a pin standing for several threads opens them in turn.
    OpenNext(Vec<Uuid>),
    Close,
    Write(TextAreaChange),
    Post,
    Resolve,
    Reopen,
    /// Waits for a pick that pins the open thread again.
    PickAgain,
    /// Keeps the face an amber pin found, which the workspace handles.
    LooksRight,
    LookAt,
    /// Asks to switch to a branch that holds an answer to the open thread.
    OpenBranch(BranchId),
    Menu(Uuid),
    Edit(Uuid),
    CancelEdit,
    AskDelete(Uuid),
    CancelDelete,
    Delete,
    ShowPins(bool),
    Filter(ThreadFilter),
    TogglePanel,
    ToggleResolved,
    CardSize(iced::Size),
}

impl CommentMessage {
    /// Whether it writes nothing, so it works while the tab shows an earlier state in History or
    /// belongs to somebody who may only view the project.
    #[must_use]
    pub const fn reads(&self) -> bool {
        match self {
            Self::Open(_)
            | Self::OpenNext(_)
            | Self::Close
            | Self::LookAt
            | Self::OpenBranch(_)
            | Self::CancelEdit
            | Self::CancelDelete
            | Self::ShowPins(_)
            | Self::Filter(_)
            | Self::TogglePanel
            | Self::ToggleResolved
            | Self::CardSize(_) => true,
            Self::Tool
            | Self::Whole
            | Self::Write(_)
            | Self::Post
            | Self::Resolve
            | Self::Reopen
            | Self::PickAgain
            | Self::LooksRight
            | Self::Menu(_)
            | Self::Edit(_)
            | Self::AskDelete(_)
            | Self::Delete => false,
        }
    }
}

/// The numbered threads about the data of `cx`, in order.
fn threads<'v, S>(cx: &ViewContext<'v, S>) -> impl Iterator<Item = (usize, &'v Thread)> {
    annotations::threads_about(cx.view, cx.data)
        .into_iter()
        .map(|listed| (listed.number, listed.thread))
}

fn thread<'v, S>(cx: &ViewContext<'v, S>, id: Uuid) -> Option<(usize, &'v Thread)> {
    threads(cx).find(|(_, thread)| thread.id == id)
}

impl CommentSession {
    /// Whether the panel lists `thread` to `me`.
    fn lists(&self, thread: &Thread, me: UserId) -> bool {
        self.filter == ThreadFilter::All || thread.has_words_of(me)
    }

    /// Lists the threads of everyone, as before `Mine`.
    pub const fn show_all(&mut self) {
        self.filter = ThreadFilter::All;
    }

    fn content(&mut self, data: DataId, field: Field, start: &str) -> &mut TextAreaContent {
        self.texts
            .entry((data, field))
            .or_insert_with(|| TextAreaContent::new(start))
    }
}

/// The face or edge picked last in `viewport` as shown, and the point clicked on it.
#[must_use]
pub fn picked_item(viewport: &viewport::Viewport) -> Option<(TopoRef, [f64; 3])> {
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    let view = &state.view;
    let pick = view
        .selected
        .iter()
        .filter(|pick| matches!(pick.kind, SubshapeKind::Face | SubshapeKind::Edge))
        .max_by_key(|pick| view.last_pick().is_some_and(|last| last.name == pick.name))?;
    let at = view
        .clicked
        .as_ref()
        .filter(|(name, _)| *name == pick.name)
        .map_or(pick.fingerprint.centroid, |(_, at)| {
            at.to_array().map(f64::from)
        });
    Some((pick.reference(), at))
}

/// What an item of `kind` is called at the start of a title.
#[must_use]
pub fn kind_name(kind: SubshapeKind) -> &'static str {
    match kind {
        SubshapeKind::Face => words::kit_face(),
        SubshapeKind::Edge => words::kit_edge(),
        SubshapeKind::Vertex => words::kit_corner(),
    }
}

impl Comments {
    /// The `Comment` tool of the Inspect group, greyed with `blocker` as its tip while it is set.
    #[must_use]
    pub fn tool(&self, blocker: Option<&'static str>) -> icara::Tool<CommentMessage> {
        icara::Tool::new(
            icara::Icon::Comment,
            words::kit_comment_tool(),
            self.waiting == Some(Waiting::New),
            blocker.is_none().then_some(CommentMessage::Tool),
        )
        .help(Some(crate::tool_help::COMMENT))
        .tip(blocker)
        .search_names(texts::list(words::kit_comment_search()))
        .fit(icara::Fit::Partial)
    }

    /// What the next pick in the view is for, `None` while no comment waits for one.
    #[must_use]
    pub const fn waiting(&self) -> Option<Waiting> {
        self.waiting
    }

    /// Whether a card is open.
    #[must_use]
    pub const fn open(&self) -> bool {
        self.card.is_some()
    }

    /// The thread whose card is open and its pin.
    #[must_use]
    pub fn open_pin<'v, S>(&self, cx: &ViewContext<'v, S>) -> Option<(Uuid, &'v Pin)> {
        let Some(Card::Thread(id)) = self.card else {
            return None;
        };
        Some((id, &thread(cx, id)?.1.pin))
    }

    /// The next pick in the view is for `waiting`.
    pub const fn wait_for_pick(&mut self, waiting: Waiting) {
        self.close();
        self.waiting = Some(waiting);
    }

    /// No pick is for a comment any more.
    pub const fn stop_waiting(&mut self) {
        self.waiting = None;
    }

    /// Hands over the pick a comment waited for, `None` when none did.
    pub fn picked<S: SharesComments>(
        &mut self,
        cx: &mut Context<'_, S>,
        pin: Pin,
    ) -> Option<iced::Task<CommentMessage>> {
        match self.waiting.take()? {
            Waiting::New => Some(self.start(cx, pin)),
            Waiting::Again(thread) => {
                self.pin_again(cx, thread, pin);
                self.card = Some(Card::Thread(thread));
                Some(iced::Task::none())
            }
        }
    }

    /// Opens the card of a new comment on `pin` with the caret in it.
    pub fn start<S: SharesComments>(
        &mut self,
        cx: &mut Context<'_, S>,
        pin: Pin,
    ) -> iced::Task<CommentMessage> {
        self.close();
        self.waiting = None;
        self.states.remove(&UNPOSTED);
        self.card = Some(Card::New);
        let data = cx.data;
        let shared = cx.shared.comments_mut();
        shared.places.insert(data, pin);
        shared.content(data, Field::New, "");
        icara::system_keyboard::focus_lines(FIELD)
    }

    /// Pins `thread` to `pin`.
    pub fn pin_again<S>(&mut self, cx: &mut Context<'_, S>, thread: Uuid, pin: Pin) {
        self.states.remove(&thread);
        write(cx, AnnotationsChange::SetPin { thread, pin });
    }

    /// Closes the card, keeping what was typed.
    pub const fn close(&mut self) {
        self.card = None;
        self.editing = None;
        self.menu = None;
        self.deleting = None;
    }

    /// One level of the Esc ladder, `false` when nothing was left to back out of.
    pub const fn escape(&mut self) -> bool {
        if self.menu.take().is_some()
            || self.deleting.take().is_some()
            || self.editing.take().is_some()
            || self.waiting.take().is_some()
        {
            return true;
        }
        let open = self.open();
        self.close();
        open
    }

    pub fn update<S: SharesComments>(
        &mut self,
        cx: &mut Context<'_, S>,
        message: CommentMessage,
    ) -> iced::Task<CommentMessage> {
        use workspace::Read;
        let data = cx.data;
        if !matches!(
            message,
            CommentMessage::Menu(_) | CommentMessage::CardSize(_)
        ) {
            self.menu = None;
        }
        let open = match self.card {
            Some(Card::Thread(id)) => thread(&cx.read(), id).map(|(_, thread)| thread.clone()),
            _ => None,
        };
        match message {
            CommentMessage::Tool | CommentMessage::LooksRight => {}
            CommentMessage::Whole => {
                let on = Target::Whole;
                return self.start(cx, Pin { data, on });
            }
            CommentMessage::Open(thread) => return self.show(cx, thread),
            CommentMessage::OpenNext(threads) => {
                let open = threads
                    .iter()
                    .position(|id| self.card == Some(Card::Thread(*id)));
                let next = open.map_or(0, |at| (at + 1) % threads.len());
                if let Some(thread) = threads.get(next) {
                    return self.show(cx, *thread);
                }
            }
            CommentMessage::Close => self.close(),
            CommentMessage::Write(change) => {
                if let Some(field) = self.field() {
                    cx.shared
                        .comments_mut()
                        .content(data, field, "")
                        .apply(change);
                }
            }
            CommentMessage::Post => {
                let answer = matches!(self.field(), Some(Field::Answer(_)));
                self.post(cx);
                if answer {
                    return iced::widget::operation::snap_to_end(WRITTEN);
                }
            }
            CommentMessage::Resolve => {
                if let Some(thread) = open {
                    self.resolve(cx, thread.id);
                }
            }
            CommentMessage::Reopen => {
                if let Some(thread) = open {
                    write(cx, AnnotationsChange::Reopen { thread: thread.id });
                }
            }
            CommentMessage::PickAgain => {
                if let Some(thread) = open {
                    self.wait_for_pick(Waiting::Again(thread.id));
                }
            }
            CommentMessage::LookAt => self.look_at(cx),
            CommentMessage::OpenBranch(branch) => cx.request(Request::OpenBranch(branch)),
            CommentMessage::Menu(comment) => {
                self.menu = (self.menu != Some(comment)).then_some(comment);
            }
            CommentMessage::Edit(comment) => {
                let written = open.and_then(|thread| {
                    let text = &thread.comments.iter().find(|c| c.id == comment)?.text;
                    Some((Field::Edit(thread.id, comment), text.clone()))
                });
                if let Some((field, text)) = written {
                    self.editing = Some(comment);
                    cx.shared.comments_mut().content(data, field, &text);
                    return icara::system_keyboard::focus_lines(FIELD);
                }
            }
            CommentMessage::CancelEdit => {
                if let Some(field) = self.field() {
                    cx.shared.comments_mut().texts.remove(&(data, field));
                }
                self.editing = None;
            }
            CommentMessage::AskDelete(comment) => self.deleting = Some(comment),
            CommentMessage::CancelDelete => self.deleting = None,
            CommentMessage::Delete => {
                if let (Some(thread), Some(comment)) = (open, self.deleting.take()) {
                    let thread = thread.id;
                    write(cx, AnnotationsChange::DeleteComment { thread, comment });
                }
            }
            CommentMessage::ShowPins(shown) => cx.shared.comments_mut().pins_hidden = !shown,
            CommentMessage::Filter(filter) => cx.shared.comments_mut().filter = filter,
            CommentMessage::TogglePanel => cx.shared.comments_mut().collapsed ^= true,
            CommentMessage::ToggleResolved => cx.shared.comments_mut().resolved_shown ^= true,
            CommentMessage::CardSize(size) => self.card_size = size,
        }
        iced::Task::none()
    }

    /// What was typed into the cards of the data of `cx` and is not posted yet.
    #[must_use]
    pub fn typed<S: SharesComments>(cx: &ViewContext<'_, S>) -> Vec<Typed> {
        let data = cx.data;
        let texts = cx.shared.comments().texts.iter();
        let typed = texts.filter(|((about, _), text)| *about == data && !text.is_blank());
        let typed = typed.filter_map(|((_, field), text)| {
            let text = text.text();
            match *field {
                Field::New => Typed::of_document(&text),
                Field::Answer(id) => {
                    let name = words::kit_comment_number(thread(cx, id)?.0);
                    Typed::name(name, &text, move |_, view| holds(view, data, id, None))
                }
                Field::Edit(id, comment) => {
                    let (_, thread) = thread(cx, id)?;
                    let written = thread.comments.iter().find(|c| c.id == comment)?;
                    if written.text == text {
                        return None;
                    }
                    let name = first_words(&written.text).to_owned();
                    Typed::name(name, &text, move |_, view| {
                        holds(view, data, id, Some(comment))
                    })
                }
            }
        });
        typed.collect()
    }

    /// What the text field of the open card writes.
    const fn field(&self) -> Option<Field> {
        match (self.card, self.editing) {
            (Some(Card::New), _) => Some(Field::New),
            (Some(Card::Thread(thread)), Some(comment)) => Some(Field::Edit(thread, comment)),
            (Some(Card::Thread(thread)), None) => Some(Field::Answer(thread)),
            (None, _) => None,
        }
    }

    /// Opens the card of `thread` at its first comment.
    fn show<S: SharesComments>(
        &mut self,
        cx: &mut Context<'_, S>,
        thread: Uuid,
    ) -> iced::Task<CommentMessage> {
        self.close();
        self.waiting = None;
        self.card = Some(Card::Thread(thread));
        let data = cx.data;
        cx.shared
            .comments_mut()
            .content(data, Field::Answer(thread), "");
        cx.request(Request::ShowView);
        iced::widget::operation::snap_to(WRITTEN, iced::widget::scrollable::RelativeOffset::START)
    }

    /// Posts what the open card's field holds. `false` when it holds nothing or the project takes
    /// no change now, which keeps it.
    fn post<S: SharesComments>(&mut self, cx: &mut Context<'_, S>) -> bool {
        let Some(field) = self.field() else {
            return false;
        };
        let key = (cx.data, field);
        let shared = cx.shared.comments();
        let Some(text) = shared.texts.get(&key).filter(|text| !text.is_blank()) else {
            return false;
        };
        let text = text.text().trim_end().to_string();
        let comment = |text| Comment::new(cx.project.user(), project::now_wall_clock(), text);
        let change = match field {
            Field::New => {
                let Some(pin) = shared.places.get(&cx.data).cloned() else {
                    return false;
                };
                AnnotationsChange::AddThread {
                    thread: Uuid::new_v4(),
                    pin,
                    comment: comment(text),
                }
            }
            Field::Answer(thread) => AnnotationsChange::Answer {
                thread,
                comment: comment(text),
            },
            Field::Edit(thread, comment) => AnnotationsChange::EditText {
                thread,
                comment,
                text,
            },
        };
        if !write(cx, change) {
            return false;
        }
        let shared = cx.shared.comments_mut();
        shared.texts.remove(&key);
        match field {
            Field::New => {
                shared.places.remove(&key.0);
                self.close();
            }
            Field::Answer(_) => {
                shared.content(key.0, field, "");
            }
            Field::Edit(..) => self.editing = None,
        }
        true
    }

    /// Posts a typed answer to the open thread `id`, then resolves it.
    fn resolve<S: SharesComments>(&mut self, cx: &mut Context<'_, S>, id: Uuid) {
        use workspace::Read;
        if self.can_post(&cx.read()) && !self.post(cx) {
            return;
        }
        let resolve = thread(&cx.read(), id).map(|(_, thread)| thread.resolve());
        if resolve.is_some_and(|resolve| write(cx, resolve)) {
            self.close();
        }
    }

    /// Moves the camera to the pin of the open thread.
    fn look_at<S: SharesComments>(&self, cx: &Context<'_, S>) {
        use workspace::Read;
        let Some(Card::Thread(id)) = self.card else {
            return;
        };
        let read = cx.read();
        let Some(at) = thread(&read, id).and_then(|(_, thread)| self.place(thread)) else {
            return;
        };
        let bounds = cx.viewport.bounds();
        let behind = self.sight.behind(id);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let mesh = s.view.mesh.as_ref().filter(|_| behind);
                let out = mesh
                    .and_then(modeling_workspace::viewport::state::DrawnMesh::get)
                    .and_then(|mesh| modeling_workspace::viewport::pins::outward(&mesh, at));
                s.look_at_point(at, out, bounds);
            });
    }

    /// Catches up with the project and drops what it no longer holds.
    pub fn sync<S: SharesComments>(&mut self, cx: &mut Context<'_, S>) {
        use workspace::Read;
        let same = self.named.ptr_eq(&std::sync::Arc::downgrade(cx.view));
        // Another branch can take an answer, also of somebody new, while this one stays as it is.
        if !same || self.elsewhere_read != cx.project.log_len() {
            self.elsewhere_read = cx.project.log_len();
            self.elsewhere = answers_elsewhere(cx);
            // A project may hold any text for one.
            let names = cx.project.user_names().into_iter();
            self.names = names
                .filter_map(|(user, name)| Some((user, Name::try_from(name).ok()?)))
                .collect();
        }
        if same {
            return;
        }
        self.named = std::sync::Arc::downgrade(cx.view);
        let read = cx.read();
        let gone = |id| thread(&read, id).is_none();
        if matches!(self.card, Some(Card::Thread(id)) if gone(id)) {
            self.close();
        }
        if matches!(self.waiting, Some(Waiting::Again(id)) if gone(id)) {
            self.waiting = None;
        }
    }

    /// The pins of the threads about the data of `cx`, to look up in its model.
    pub fn pins<'v, S>(cx: &ViewContext<'v, S>) -> impl Iterator<Item = (Uuid, &'v Pin)> {
        threads(cx).map(|(_, thread)| (thread.id, &thread.pin))
    }

    /// The pin of the comment being written, to look up with the others where the model moves it.
    #[must_use]
    pub fn unposted<'v, S: SharesComments>(
        &self,
        cx: &ViewContext<'v, S>,
    ) -> Option<(Uuid, &'v Pin)> {
        (self.card == Some(Card::New))
            .then(|| cx.shared.comments().places.get(&cx.data))
            .flatten()
            .map(|pin| (UNPOSTED, pin))
    }

    /// Whether the finished model the pins are looked up in is there.
    pub const fn set_model_ready(&mut self, ready: bool) {
        self.model_ready = ready;
    }

    /// Takes where the look-up found the pins. One left out stays where it was found last.
    pub fn found(&mut self, states: HashMap<Uuid, PinState>) {
        self.states.extend(states);
    }

    /// Where the pin of `thread` was last found.
    fn state(&self, thread: &Thread) -> PinState {
        self.pin_state(thread.id, &thread.pin)
    }

    /// Where `pin` of `thread` was last found. A pin no finished model was asked about is where it
    /// was put, and one on a placed part nowhere yet.
    fn pin_state(&self, thread: Uuid, pin: &Pin) -> PinState {
        self.states.get(&thread).copied().unwrap_or(match pin.on {
            Target::Whole => PinState::Document,
            Target::Item {
                instance: None, at, ..
            } => PinState::Found { at },
            Target::Placement(_) | Target::Item { .. } => PinState::NotBuilt,
        })
    }

    /// The point of the model the pin of `thread` sits on.
    fn place(&self, thread: &Thread) -> Option<glam::Vec3> {
        self.pin_place(thread.id, &thread.pin)
    }

    fn pin_place(&self, thread: Uuid, pin: &Pin) -> Option<glam::Vec3> {
        match self.pin_state(thread, pin) {
            PinState::Found { at } | PinState::Unsure { at } => Some(point(at)),
            _ => None,
        }
    }

    /// The name `user` signs with, for the person `me`.
    fn name(&self, user: UserId, me: UserId) -> &str {
        let unnamed = if user == me {
            words::kit_comment_you()
        } else {
            words::kit_comment_someone()
        };
        self.names.get(&user).map_or(unnamed, Name::as_str)
    }
}

/// The answers the tab lacks, with the names of their branches. An earlier state in History shows
/// only itself.
fn answers_elsewhere<S>(cx: &Context<'_, S>) -> HashMap<Uuid, Vec<(OtherAnswer, String)>> {
    if cx.read_only.is_some() {
        return HashMap::new();
    }
    let list = cx.project.branch_list_in(cx.view).unwrap_or_default();
    let named = |answer: OtherAnswer| {
        let name = list.name(answer.branch)?.to_owned();
        Some((answer, name))
    };
    annotations::answers_elsewhere(cx.project, cx.reg, cx.view, cx.data)
        .into_iter()
        .map(|(thread, answers)| (thread, answers.into_iter().filter_map(named).collect()))
        .collect()
}

#[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
fn point(at: [f64; 3]) -> glam::Vec3 {
    glam::Vec3::from_array(at.map(|n| n as f32))
}

/// What a pin sits on, which has sentences of its own.
#[derive(Clone, Copy)]
enum Pinned {
    Face,
    Edge,
    Part,
}

fn pinned_kind(pin: &Pin) -> Pinned {
    match &pin.on {
        Target::Item { on, .. } if on.name.kind == SubshapeKind::Edge => Pinned::Edge,
        Target::Placement(_) => Pinned::Part,
        _ => Pinned::Face,
    }
}

/// The first line of the first comment of `thread` that is not deleted.
fn first_line(thread: &Thread) -> &str {
    thread
        .comments
        .iter()
        .find(|comment| !comment.deleted)
        .map_or("", |comment| first_words(&comment.text))
}

/// The first line of `text` that says something.
fn first_words(text: &str) -> &str {
    let mut lines = text.lines().map(str::trim);
    lines.find(|line| !line.is_empty()).unwrap_or_default()
}

/// Whether `view` still shows `thread` about `data`, and `comment` in it when one is asked for.
fn holds(view: &project::ProjectView, data: DataId, thread: Uuid, comment: Option<Uuid>) -> bool {
    let mut threads = annotations::threads_about(view, data).into_iter();
    let thread = threads.find(|listed| listed.thread.id == thread);
    thread.is_some_and(|listed| {
        let mut comments = listed.thread.comments.iter();
        comment.is_none_or(|id| comments.any(|c| c.id == id && !c.deleted))
    })
}

/// Writes `change` outside the undo of every tab, `false` when it was not taken, which a notice
/// says.
fn write<S>(cx: &mut Context<'_, S>, change: AnnotationsChange) -> bool {
    // A thread stays where it is saved, which a moved part left behind.
    let saved_in = annotations::threads_about(cx.view, cx.data)
        .into_iter()
        .find(|listed| listed.thread.id == change.thread())
        .map(|listed| listed.saved_in);
    let planned = match saved_in {
        Some(data) => annotations::plan_change_in(cx.view, data, change),
        None => annotations::plan_change(cx.project, cx.view, cx.document, change),
    };
    match planned {
        Ok(planned) => {
            let data = planned.data;
            planned.ensure.is_none_or(|cb| cx.commit_in(cb, data))
                && cx.commit_in(planned.changes, data)
        }
        Err(error) => {
            cx.request(Request::Notice(error.to_string()));
            false
        }
    }
}
