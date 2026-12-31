//! What the user typed for something another person deletes meanwhile (`docs/specs/sessions.md`
//! section 4): a name, a comment, a note. Its field or dialog goes with the thing, and a notice
//! keeps the text until the user closes it.

use crate::explorer::Item;
use crate::home::Draft;
use crate::in_place::{way_ends, Ended};
use crate::session_boxes::words;
use crate::undo::notice_text;
use crate::{App, Message};
use iced::widget::{column, container, row, text};
use project::{Change, DataId, DocumentId, LogEntry, LogPayload, Project, ProjectView};
use std::borrow::Cow;
use std::collections::{HashSet, VecDeque};
use std::path::Path;
use workspace::{InPlace, Typed};

/// The widest the notice gets.
const WIDTH: f32 = 420.0;
/// The tallest the typed text shows before it scrolls.
const TALLEST: f32 = 96.0;
/// What the rest of the notice and what lies around it take of a low window.
const REST: f32 = 270.0;
/// Below this height of the window, a phone on its side with its keyboard open, only the sentence
/// and the buttons have room.
const LOW: f32 = 300.0;
/// How many letters of a name the notice shows.
const LONGEST_NAME: usize = 40;

#[derive(Default)]
pub struct TypedTexts {
    /// What the notice has to tell, one at a time.
    lost: VecDeque<Lost>,
    /// Whether the text in the notice was copied, `None` before a press on Copy.
    copied: Option<bool>,
}

/// What was typed into a project right before it takes in what was written elsewhere.
pub struct TypedBefore {
    /// The length of its log then.
    held: usize,
    typed: Vec<Waiting>,
}

/// A text nothing saved yet.
struct Waiting {
    typed: Typed,
    place: Place,
    /// The data the text is for itself, `None` when it is for a thing in it.
    of: Option<DataId>,
    /// Where the data is edited in place, which its fields go with too.
    placed: Option<Placed>,
}

/// What leads to a part edited in place.
struct Placed {
    at: InPlace,
    /// What each of its instances placed when editing it began, the part last.
    sources: Vec<DataId>,
    /// What its instances are called, the outermost first.
    names: Vec<String>,
    /// What the assembly on screen is called.
    around: String,
    /// Where each of the instances is.
    places: Vec<Place>,
}

/// Where a thing is, which tells the entries that can have deleted it.
enum Place {
    Document {
        /// The document, and those that hold what is written about it.
        ids: Vec<DocumentId>,
        path: Option<project::Path>,
        data: Vec<DataId>,
    },
    /// Among the folders of the project.
    Folders,
    /// In the list of branches, which all of them share.
    Branches,
}

/// A text whose thing is gone.
#[derive(Debug, PartialEq, Eq)]
struct Lost {
    /// Who deleted what, as a sentence.
    said: String,
    /// Empty where a dialog held choices alone.
    text: String,
}

/// Who deleted a thing.
#[derive(Clone)]
enum By {
    Named(String),
    /// Another person without a name, or one of several.
    Somebody,
    /// The user in another window.
    Window,
    /// Nobody can tell.
    Unknown,
}

#[derive(Debug, Clone, Copy)]
pub enum TypedMessage {
    Copy,
    #[cfg(target_arch = "wasm32")]
    Copied(bool),
    Close,
}

impl Place {
    fn of_document(view: &ProjectView, id: DocumentId) -> Option<Self> {
        let document = view.open_document(id)?;
        Some(Self::Document {
            ids: vec![id],
            path: document.path().cloned(),
            data: document.data().to_vec(),
        })
    }

    /// Whether `entry` can have deleted a thing here. Says yes when in doubt.
    fn is_changed_by(&self, entry: &LogEntry) -> bool {
        let undoes = matches!(entry.payload(), LogPayload::Undo | LogPayload::Redo);
        match self {
            Self::Branches => true,
            Self::Folders if undoes => entry.scope().is_none(),
            Self::Folders => entry.changes().iter().any(|change| {
                matches!(
                    change,
                    Change::DeleteFolder(_)
                        | Change::MoveFolder { .. }
                        | Change::DeleteDocument(_)
                        | Change::MoveDocument { .. }
                )
            }),
            Self::Document { data, .. } if undoes => {
                entry.scope().is_none_or(|scope| data.contains(&scope))
            }
            Self::Document { ids, path, data } => {
                entry.changes().iter().any(|change| match change {
                    Change::DeleteDocument(id) => ids.contains(id),
                    Change::DeleteFolder(folder) => {
                        path.as_ref().is_some_and(|path| path.is_inside(folder))
                    }
                    Change::DeleteData(id)
                    | Change::MoveData { id, .. }
                    | Change::Transaction { id, .. }
                    | Change::Resolve { id: Some(id), .. } => data.contains(id),
                    _ => false,
                })
            }
        }
    }
}

impl By {
    /// Who deleted a thing in `place` that was still there when the log of `project` held `held`
    /// entries. Names a person only when nobody else can have done it.
    fn since(held: usize, project: &Project, place: &Place) -> Self {
        let branch = project.current_branch();
        let entries = project.log().get(held..).unwrap_or_default().iter();
        let entries = entries.filter(|entry| entry.changes_the_design());
        let mut users = HashSet::new();
        for entry in entries {
            let session = entry.key().session;
            let shows = matches!(place, Place::Branches)
                || project.branch_of(session).is_none_or(|on| on == branch);
            if !shows {
                continue;
            }
            // Whoever merged a branch need not be the one who deleted something on it.
            if matches!(entry.payload(), LogPayload::MergeBranch { .. }) {
                return Self::Unknown;
            }
            if place.is_changed_by(entry) {
                users.insert(project.user_of(session));
            }
        }
        let here = users.remove(&Some(project.user()));
        let mut others = users.into_iter();
        match (here, others.next(), others.next()) {
            (true, None, _) => Self::Window,
            (true, ..) | (false, None, _) => Self::Unknown,
            (false, Some(Some(user)), None) => {
                let name = project.user_names().remove(&user);
                let name = name.and_then(|name| session::Name::try_from(name).ok());
                name.map_or(Self::Somebody, |name| Self::Named(name.as_str().into()))
            }
            (false, Some(_), _) => Self::Somebody,
        }
    }

    fn deleted(self, thing: &str) -> String {
        let name = shown_name(thing);
        match self {
            Self::Named(who) => words::sessions_deleted_by(name, who),
            Self::Somebody => words::sessions_deleted_by_somebody(name),
            Self::Window => words::sessions_deleted_in_window(name),
            Self::Unknown => words::sessions_deleted(name),
        }
    }
}

impl Placed {
    /// What of it leads to the part no more in `view`, by its name, why, and where that happened.
    fn gone(&self, view: &ProjectView) -> Option<(&str, Ended, &Place)> {
        if view.module_of(self.at.around).is_none() {
            return Some((&self.around, Ended::Deleted, self.places.first()?));
        }
        let (at, how) = way_ends(view, &self.at, &self.sources)?;
        // An assembly it placed was deleted where the next instance is.
        let place = at + usize::from(how == Ended::Deleted);
        Some((self.names.get(at)?, how, self.places.get(place)?))
    }
}

impl App {
    /// What is typed into the project at `path` and not saved, right before it takes in what was
    /// written elsewhere.
    pub(crate) fn typed_before(&self, path: &Path) -> TypedBefore {
        let held = self
            .project_of(path)
            .map_or(0, |(project, _)| project.log_len());
        let tabs = (0..self.tabs.len()).filter(|index| self.tabs[*index].path == path);
        let mut typed: Vec<_> = tabs.flat_map(|index| self.typed_in_tab(index)).collect();
        typed.extend(self.typed_on_page(path));
        if let Some((project, view)) = self.project_of(path) {
            typed.retain(|waiting| (waiting.typed.held)(project, view));
        }
        TypedBefore { held, typed }
    }

    /// Has the notice tell of what was typed `before` for things of the project at `path` that are
    /// gone now. Returns the data it says are deleted themselves.
    pub(crate) fn tell_lost_texts(&mut self, path: &Path, before: TypedBefore) -> Vec<DataId> {
        let TypedBefore { held, typed } = before;
        let follows = self.follow_renamed_folder(path, held);
        let Some((project, view)) = self.project_of(path) else {
            return Vec::new();
        };
        let mut told = Vec::new();
        let mut lost = Vec::new();
        for Waiting {
            typed,
            place,
            of,
            placed,
        } in typed
        {
            if follows && matches!(place, Place::Folders) {
                continue;
            }
            let stays = (typed.held)(project, view);
            let (thing, how, place) = if stays {
                let Some(gone) = placed.as_ref().and_then(|placed| placed.gone(view)) else {
                    continue;
                };
                gone
            } else {
                told.extend(of);
                let thing = typed.about.as_deref().unwrap_or_default();
                (thing, Ended::Deleted, &place)
            };
            lost.push(Lost {
                said: match how {
                    Ended::Replaced => words::sessions_replaced(shown_name(thing)),
                    Ended::Removed | Ended::Deleted => {
                        By::since(held, project, place).deleted(thing)
                    }
                },
                text: typed.text,
            });
        }
        for lost in lost {
            if !self.typed_texts.lost.contains(&lost) {
                self.typed_texts.lost.push_back(lost);
            }
        }
        told
    }

    /// What is typed in the tab at `index`, each text gone with the data of the tab too.
    fn typed_in_tab(&self, index: usize) -> Vec<Waiting> {
        let tab = &self.tabs[index];
        let data = tab.data;
        let Some((_, view)) = self.project_of(&tab.path) else {
            return Vec::new();
        };
        let place = || {
            let mut place = Place::of_document(view, view.owner_of(data)?)?;
            if let Place::Document { ids, data: all, .. } = &mut place {
                // Comments of a part stay where they were written when it moves to another document.
                for thread in annotations::threads_about(view, data) {
                    ids.extend(view.owner_of(thread.saved_in));
                    all.push(thread.saved_in);
                }
            }
            Some(place)
        };
        let Some((workspace, show)) = self.tab_workspace_now(index) else {
            return Vec::new();
        };
        let mut typed = workspace.typed(show);
        let name = workspace_kit::documents::source_name(view, data);
        let title = tab.doc_rename.as_deref().map(str::trim);
        typed.extend(title.filter(|t| *t != name).and_then(Typed::of_document));
        let placed = || {
            let host = tab.host.as_ref()?;
            let (_, assemblies) = host.sources.split_last()?;
            let holding = std::iter::once(&host.at.around).chain(assemblies);
            let places = holding.map(|data| Place::of_document(view, view.owner_of(*data)?));
            Some(Placed {
                at: host.at.clone(),
                sources: host.sources.clone(),
                names: host.names.placed().to_vec(),
                around: workspace_kit::documents::source_name(view, host.at.around),
                places: places.collect::<Option<_>>()?,
            })
        };
        let waiting = typed.into_iter().filter_map(|mut typed| {
            let of = typed.about.is_none().then_some(data);
            typed.about.get_or_insert_with(|| name.clone());
            Some(Waiting {
                typed: typed.while_held(move |_, view| view.owner_of(data).is_some()),
                place: place()?,
                of,
                placed: placed(),
            })
        });
        let branch = self.typed_branch_name(index).map(|typed| Waiting {
            typed,
            place: Place::Branches,
            of: None,
            placed: None,
        });
        waiting.chain(branch).collect()
    }

    /// The name typed for a document, an inline part or a folder on the page of the project at
    /// `path`.
    fn typed_on_page(&self, path: &Path) -> Option<Waiting> {
        if self.home_view.project_path() != Some(path) {
            return None;
        }
        let Some(Draft::Rename { item, name: typed }) = &self.home.draft else {
            return None;
        };
        let view = self.project_view_of(path)?;
        let (name, place, of) = match item {
            Item::Document(id) => {
                let document = view.open_document(*id)?;
                (
                    document.name().into_owned(),
                    Place::of_document(view, *id)?,
                    Some(document.primary()),
                )
            }
            Item::Part(data) => (
                workspace_kit::documents::inline_host(view, *data)?.1,
                Place::of_document(view, view.owner_of(*data)?)?,
                Some(*data),
            ),
            Item::Folder(folder) => (folder.get_name().into_owned(), Place::Folders, None),
        };
        let item = item.clone();
        Some(Waiting {
            typed: Typed::name(name, typed, move |_, view| item.is_in(view))?,
            place,
            of,
            placed: None,
        })
    }

    /// Keeps the name typed for a folder on the page with that folder when what the project at
    /// `path` took in since its log held `held` entries renames or moves it, also by an undo.
    /// Returns whether it did.
    fn follow_renamed_folder(&mut self, path: &Path, held: usize) -> bool {
        if self.home_view.project_path() != Some(path) {
            return false;
        }
        let Some(Draft::Rename {
            item: Item::Folder(folder),
            ..
        }) = &self.home.draft
        else {
            return false;
        };
        let Some((project, view)) = self.project_of(path) else {
            return false;
        };
        let folders = view.folders();
        if folders.contains(folder) {
            return false;
        }
        let Some(now) = moved_to(project, held, folder, |path| folders.contains(path)) else {
            return false;
        };
        if let Some(Draft::Rename { item, .. }) = &mut self.home.draft {
            *item = Item::Folder(now);
        }
        true
    }

    /// Closes the name field on the page and the one of a branch once their thing is gone.
    pub(crate) fn drop_stale_names(&mut self) {
        let path = self.home_view.project_path();
        let view = path.and_then(|path| self.project_view_of(path));
        let gone = matches!(
            (&self.home.draft, view),
            (Some(Draft::Rename { item, .. }), Some(view)) if !item.is_in(view)
        );
        if gone {
            self.home.draft = None;
        }
        self.drop_deleted_branch_name();
    }

    pub(crate) fn update_typed_text(&mut self, message: TypedMessage) -> iced::Task<Message> {
        match message {
            TypedMessage::Copy => {
                let Some(text) = self.typed_texts.lost.front().map(|lost| lost.text.clone()) else {
                    return iced::Task::none();
                };
                #[cfg(target_arch = "wasm32")]
                return iced::Task::future(crate::web::copy(text))
                    .map(|done| Message::TypedText(TypedMessage::Copied(done)));
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.typed_texts.copied = Some(true);
                    return iced::clipboard::write(text);
                }
            }
            #[cfg(target_arch = "wasm32")]
            TypedMessage::Copied(done) => self.typed_texts.copied = Some(done),
            TypedMessage::Close => {
                self.typed_texts.lost.pop_front();
                self.typed_texts.copied = None;
            }
        }
        iced::Task::none()
    }

    /// The notice with the oldest lost text. A `shielded` one keeps presses from what lies under
    /// it.
    pub(crate) fn lost_text(&self, shielded: bool) -> Option<iced::Element<'_, Message>> {
        use icara::theme::{DIMMED_INK, TEXT_SMALL};
        let Lost { said, text: typed } = self.typed_texts.lost.front()?;
        let small = |words: Cow<'static, str>| text(words).size(TEXT_SMALL).color(DIMMED_INK);
        let button = |label, message| icara::pill_button(label, Some(Message::TypedText(message)));
        let close = button(texts::common::common_close(), TypedMessage::Close);
        let copy = match self.typed_texts.copied {
            Some(true) => words::sessions_typed_copied(),
            Some(false) => words::sessions_typed_not_copied(),
            None => words::sessions_typed_copy(),
        };
        let copy = (!typed.is_empty()).then(|| button(copy, TypedMessage::Copy));
        let more = self.typed_texts.lost.len() - 1;
        let more = (more > 0).then(|| small(words::sessions_more_deleted(more).into()));
        let buttons = row![].push(copy).push(close).push(more).spacing(8);
        let buttons = buttons.align_y(iced::Alignment::Center);
        let said = icara::focus::alert(notice_text(said.clone()));
        let widest = (self.window.width - 32.0).max(120.0);
        let notice = if self.window.height < LOW {
            let line = row![said, buttons].spacing(12);
            container(line.align_y(iced::Alignment::Center))
                .padding([3, 12])
                .max_width(widest)
        } else {
            let mut content = column![said].spacing(8);
            if typed.is_empty() {
                content = content.push(small(words::sessions_choices_lost().into()));
            } else {
                let words = container(notice_text(typed.clone())).padding(iced::Padding {
                    right: 12.0,
                    ..iced::Padding::ZERO
                });
                let tallest = (self.window.height - REST).min(TALLEST);
                content = content
                    .push(small(words::sessions_typed_for_it().into()))
                    .push(container(icara::scrollable(words)).max_height(tallest));
            }
            container(content.push(buttons))
                .padding(12)
                .max_width(widest.min(WIDTH))
        };
        let notice = notice.style(icara::theme::panel_style);
        Some(if shielded {
            icara::shield(notice)
        } else {
            notice.into()
        })
    }

    /// What the notice says and keeps, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn lost_text_dump(&self) -> Option<String> {
        let Lost { said, text } = self.typed_texts.lost.front()?;
        let more = self.typed_texts.lost.len() - 1;
        Some(format!("{said} typed={text:?} more={more}"))
    }
}

/// `thing` as the notice names it, cut to its longest and without what breaks a sentence.
fn shown_name(thing: &str) -> String {
    let thing = thing.replace(session::unfit, " ");
    let mut name: String = thing.trim().chars().take(LONGEST_NAME).collect();
    if name.len() < thing.trim().len() {
        name.truncate(name.trim_end().len());
        name.push('…');
    }
    name
}

/// Where the renames in the log of `project`, first those since it held `held` entries, led
/// `folder`, for one that is `there`. An undo leads back.
fn moved_to(
    project: &Project,
    held: usize,
    folder: &project::Path,
    there: impl Fn(&project::Path) -> bool,
) -> Option<project::Path> {
    let branch = project.current_branch();
    let shows = |entry: &&LogEntry| {
        let on = project.branch_of(entry.key().session);
        on.is_none_or(|on| on == branch)
    };
    let (before, since) = project.log().split_at_checked(held)?;
    let renames = |entries: &[LogEntry]| {
        let changes = entries.iter().filter(shows).flat_map(LogEntry::changes);
        let renames = changes.filter_map(|change| match change {
            Change::MoveFolder { old_path, new_path } => Some((old_path.clone(), new_path.clone())),
            _ => None,
        });
        renames.collect::<Vec<_>>()
    };
    let follow = |renames: &mut dyn Iterator<Item = (project::Path, project::Path)>| {
        let mut now = folder.clone();
        for (from, to) in renames {
            now = now.rebased(&from, &to).unwrap_or(now);
            if there(&now) {
                return Some(now);
            }
        }
        None
    };
    let new = renames(since);
    if let Some(now) = follow(&mut new.iter().cloned()) {
        return Some(now);
    }
    let undoes = |entry: &LogEntry| {
        entry.scope().is_none() && matches!(entry.payload(), LogPayload::Undo | LogPayload::Redo)
    };
    if !since.iter().filter(shows).any(undoes) {
        return None;
    }
    let mut all = renames(before);
    all.extend(new);
    let back = all
        .iter()
        .rev()
        .map(|(from, to)| (to.clone(), from.clone()));
    follow(&mut back.into_iter()).or_else(|| follow(&mut all.iter().cloned()))
}
