//! The goals the tool search finds beside the tools, and the one whose card is open.

mod card;

use crate::layout::Gallery;
use crate::{home, App, Message};
use icara::GuidePiece;
use iced::widget::Id;
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::LazyLock;
use workspace::Facts;
use workspace_kit::kinds::Kind;

/// Letters a typed word may have beyond the word it fits, as in `holes` and `printing`.
const ENDING: usize = 3;
/// Words shorter than this fit only the same word.
const SHORT: usize = 3;
/// Tools named under a goal's title in the search.
const NAMED_TOOLS: usize = 3;
/// The entries of the document's menu the goals name.
const DOCUMENT_MENU: [&str; 2] = ["History", "New drawing"];

/// The English texts, in the order the search lists them.
static ENGLISH: LazyLock<Texts> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/goals/en.json"))
        .expect("the bundled goals are valid")
});

pub fn texts() -> &'static Texts {
    &ENGLISH
}

/// The button that shows and hides the side panels.
pub const PANELS_BUTTON: Id = Id::new("goal-panels-button");
/// The document's name in the title box, which opens its menu.
pub const DOCUMENT_NAME: Id = Id::new("goal-document-name");

/// What the user presses to bring up the control of `name`, in order.
pub fn way(name: &str) -> Vec<Id> {
    if DOCUMENT_MENU.contains(&name) {
        vec![PANELS_BUTTON, DOCUMENT_NAME]
    } else {
        Vec::new()
    }
}

/// Whether `name` in a step is a tool, no other control.
pub fn is_tool(name: &str) -> bool {
    !texts().buttons.contains(name) && !texts().panels.contains(name)
}

#[derive(Debug, Deserialize)]
pub struct Texts {
    /// The heading of the goals in the search.
    pub heading: String,
    /// What the search field says while it is empty.
    pub field: String,
    pub search_tip: String,
    pub nothing: String,
    /// The line under a pressed name the page shows no control for, `{name}` standing for it.
    missing: String,
    first: FirstTexts,
    /// Typed words that say nothing about a goal.
    small_words: BTreeSet<String>,
    /// Names in the steps that are controls but no tools.
    pub buttons: BTreeSet<String>,
    /// Names in the steps that lie in the side panels.
    pub panels: BTreeSet<String>,
    pub goals: Vec<Goal>,
}

/// The line for each [`First`].
#[derive(Debug, Deserialize)]
struct FirstTexts {
    part: Text,
    assembly: Text,
    dialog: Text,
    end_sketch: Text,
    plane: Text,
    leave_sketch: Text,
    sketch: Text,
    solid: Text,
    bodies: Text,
    parts: Text,
}

#[derive(Debug, Deserialize)]
pub struct Goal {
    pub title: String,
    /// Words that find it beside those of its title.
    words: Vec<String>,
    pub start: Start,
    /// It needs a tool the web app doesn't have.
    #[serde(default)]
    pub desktop: bool,
    steps: Vec<Text>,
}

/// A text with each `[name]` in it naming a control. It says click, which reads tap for a finger.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Text {
    Same(String),
    /// Another text where the side panels are a drawer, a layout with other controls on screen.
    Sized {
        text: String,
        small: String,
    },
}

impl Text {
    /// The text for the pointer used last, on a `small` page or a wide one.
    fn now(&self, small: bool) -> Cow<'_, str> {
        icara::pointer::tap_word(match self {
            Self::Sized { small: text, .. } if small => text,
            Self::Same(text) | Self::Sized { text, .. } => text,
        })
    }

    /// The names of the controls in it, on a page of any size.
    fn names(&self) -> impl Iterator<Item = &str> {
        let texts = match self {
            Self::Same(text) => vec![text],
            Self::Sized { text, small } => vec![text, small],
        };
        let pieces = texts.into_iter().flat_map(|text| icara::guide_pieces(text));
        pieces.filter_map(|piece| match piece {
            GuidePiece::Control(name) => Some(name),
            GuidePiece::Words(_) => None,
        })
    }
}

/// Where the first step of a goal starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Start {
    Part,
    /// A Part with a solid.
    Solid,
    /// A Part with two bodies.
    Bodies,
    /// An open sketch.
    Sketch,
    Assembly,
    /// An Assembly with two parts.
    Parts,
    /// Either kind of document.
    Any,
}

/// What to do before the first step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum First {
    OpenPart,
    OpenAssembly,
    CloseDialog,
    /// Close a new sketch that has no plane yet.
    EndSketch,
    PickPlane,
    LeaveSketch,
    OpenSketch,
    MakeSolid,
    SecondBody,
    PlaceParts,
}

impl Start {
    /// The kind of document it starts in, `None` for either.
    pub const fn kind(self) -> Option<Kind> {
        match self {
            Self::Part | Self::Solid | Self::Bodies | Self::Sketch => Some(crate::workspaces::PART),
            Self::Assembly | Self::Parts => Some(crate::workspaces::ASSEMBLY),
            Self::Any => None,
        }
    }

    /// What to do in a document of `kind` that isn't the one it starts in.
    fn elsewhere(self, kind: Kind) -> Option<First> {
        let wanted = self.kind().filter(|wanted| *wanted != kind)?;
        Some(if wanted == crate::workspaces::ASSEMBLY {
            First::OpenAssembly
        } else {
            First::OpenPart
        })
    }

    /// What is left to do in a document of its kind before this start, for a goal whose steps
    /// `begin_a_sketch` or not.
    fn first(self, facts: &Facts, begin_a_sketch: bool) -> Option<First> {
        let sketches = self == Self::Sketch;
        if facts.placing_sketch && sketches {
            Some(First::PickPlane)
        } else if facts.placing_sketch && !begin_a_sketch {
            Some(First::EndSketch)
        // A sketch waiting for its plane is in the middle of a first step that begins one.
        } else if facts.dialog.is_some() && !facts.placing_sketch {
            Some(First::CloseDialog)
        } else if facts.sketching != sketches {
            Some(if sketches {
                First::OpenSketch
            } else {
                First::LeaveSketch
            })
        } else {
            match (self, facts.bodies) {
                (Self::Solid | Self::Bodies, 0) => Some(First::MakeSolid),
                (Self::Bodies, 1) => Some(First::SecondBody),
                (Self::Parts, _) => (facts.placed < 2).then_some(First::PlaceParts),
                _ => None,
            }
        }
    }
}

/// The names of the controls in the lines before the first step.
#[cfg(debug_driver)]
pub fn first_names() -> impl Iterator<Item = &'static str> {
    let lines = [
        First::OpenPart,
        First::OpenAssembly,
        First::CloseDialog,
        First::EndSketch,
        First::PickPlane,
        First::LeaveSketch,
        First::OpenSketch,
        First::MakeSolid,
        First::SecondBody,
        First::PlaceParts,
    ];
    lines.into_iter().flat_map(|first| first.text().names())
}

impl First {
    fn text(self) -> &'static Text {
        let first = &texts().first;
        match self {
            Self::OpenPart => &first.part,
            Self::OpenAssembly => &first.assembly,
            Self::CloseDialog => &first.dialog,
            Self::EndSketch => &first.end_sketch,
            Self::PickPlane => &first.plane,
            Self::LeaveSketch => &first.leave_sketch,
            Self::OpenSketch => &first.sketch,
            Self::MakeSolid => &first.solid,
            Self::SecondBody => &first.bodies,
            Self::PlaceParts => &first.parts,
        }
    }
}

impl Goal {
    /// The names of the controls in its steps, in their order.
    pub fn names(&self) -> Vec<&str> {
        let mut names = Vec::new();
        for name in self.steps.iter().flat_map(Text::names) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// Whether its first step opens a new sketch.
    fn begins_a_sketch(&self) -> bool {
        self.steps.first().and_then(|step| step.names().next()) == Some("Sketch")
    }

    /// The first tools it uses, for its row in the search.
    pub fn tools(&self) -> String {
        let tools = self.names().into_iter().filter(|name| is_tool(name));
        tools.take(NAMED_TOOLS).collect::<Vec<_>>().join(", ")
    }

    /// Whether this app has every tool it needs.
    const fn works_here(&self) -> bool {
        !self.desktop || cfg!(not(target_arch = "wasm32"))
    }

    #[cfg(debug_driver)]
    pub const fn step_count(&self) -> usize {
        self.steps.len()
    }

    /// How many of the typed `words` fit it, and how many of these its title.
    fn fits(&self, words: &[&str]) -> (usize, usize) {
        let in_title = |word: &&&str| words_of(&self.title).any(|of| fits(word, &of));
        let anywhere = |word: &&&str| {
            in_title(word)
                || (self.words.iter())
                    .flat_map(|other| words_of(other))
                    .any(|of| fits(word, &of))
        };
        (
            words.iter().filter(anywhere).count(),
            words.iter().filter(in_title).count(),
        )
    }
}

/// The lowercase words of `text`.
fn words_of(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

/// Whether the `typed` word means the word `of`, both in lowercase.
fn fits(typed: &str, of: &str) -> bool {
    if typed.len() < SHORT || of.len() < SHORT {
        return typed == of;
    }
    of.starts_with(typed)
        || typed
            .strip_prefix(of)
            .is_some_and(|ending| ending.len() <= ENDING)
}

/// The goals that start in a document of `kind`, in the order of the text file.
pub fn of_kind(kind: Kind) -> impl Iterator<Item = &'static Goal> {
    let here =
        move |goal: &&Goal| goal.works_here() && goal.start.kind().is_none_or(|of| of == kind);
    texts().goals.iter().filter(here)
}

/// The goals `query` finds, those that start in a document of `kind` first.
pub fn find(query: &str, kind: Kind) -> Vec<&'static Goal> {
    let texts = texts();
    let typed: Vec<String> = words_of(query).collect();
    let telling = |word: &&String| !texts.small_words.contains(*word);
    let words: Vec<&str> = typed.iter().filter(telling).map(String::as_str).collect();
    let mut found: Vec<_> = texts
        .goals
        .iter()
        .filter(|goal| goal.works_here())
        .map(|goal| (goal.fits(&words), goal))
        .filter(|((fitting, _), _)| *fitting > 0)
        .collect();
    let most = found.iter().map(|((fitting, _), _)| *fitting).max();
    found.retain(|((fitting, _), _)| Some(*fitting) == most);
    found.sort_by_key(|((fitting, titled), goal)| {
        let elsewhere = goal.start.kind().is_some_and(|of| of != kind);
        (elsewhere, titled < fitting)
    });
    found.into_iter().map(|(_, goal)| goal).collect()
}

/// The open goal and what its card shows.
#[derive(Default)]
pub struct Goals {
    open: Option<&'static Goal>,
    /// What the user does before the first step.
    first: Option<First>,
    /// The start was reached once, after which only the other kind of document sets `first`.
    started: bool,
    /// The card is open on a phone, not folded to a line.
    unfolded: bool,
    /// The name the ring is drawn around.
    pub ring: Option<&'static str>,
    /// The name of the ring once the page showed its control.
    drawn: Option<&'static str>,
    /// Where the control in the ring lies in the window.
    control: Option<iced::Rectangle>,
    /// The pressed name the page shows no control for.
    missing: Option<&'static str>,
    /// The size the card last had where the view is framed beside it.
    measured: Option<iced::Size>,
}

impl Goals {
    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The control the ring lies around.
    #[cfg(debug_driver)]
    pub fn ringed(&self) -> Option<iced::Rectangle> {
        self.ring.and(self.control)
    }

    /// The name to look for on the page, with whether the ring is drawn around it.
    pub fn looked_for(&self) -> Option<(&'static str, bool)> {
        let ring = self.ring.map(|name| (name, true));
        ring.or_else(|| self.missing.map(|name| (name, false)))
    }

    /// The pressed name the card says is not on the page, `None` in the other kind of document,
    /// where the line about the kind stands in for it.
    fn said_missing(&self) -> Option<&'static str> {
        let elsewhere = matches!(self.first, Some(First::OpenPart | First::OpenAssembly));
        self.missing.filter(|_| !elsewhere)
    }

    const fn end_ring(&mut self) {
        self.ring = None;
        self.drawn = None;
    }

    /// The size of the card the view is framed beside.
    pub fn cover(&self) -> Option<iced::Size> {
        self.measured.filter(|_| self.open.is_some())
    }
}

#[derive(Debug, Clone)]
pub enum GoalMessage {
    Open(&'static Goal),
    Close,
    /// Draws the ring around the control of this name.
    Point(&'static str),
    /// The control in the ring lies here, `None` while there is none.
    Found(Option<iced::Rectangle>),
    /// A press ends the ring.
    Pressed,
    /// The page shows no control for the ring.
    Missing,
    /// Opens the card on a phone, or folds it to its line.
    Unfold(bool),
    /// The card lies here, and the view is framed beside it where it `covers` the view.
    Measured {
        card: iced::Rectangle,
        covers: bool,
    },
}

/// The message the debug driver's `msg goal:NAME` sends.
#[cfg(debug_driver)]
pub fn debug_message(name: &str, open: &Goals) -> Option<GoalMessage> {
    Some(match name.split_once(':') {
        Some(("open", title)) => {
            let title = title.replace('_', " ");
            let goal = texts().goals.iter().find(|goal| goal.title == title)?;
            GoalMessage::Open(goal)
        }
        Some(("show", label)) => {
            open.open?;
            let label = label.replace('_', " ");
            let mut names = (texts().goals.iter())
                .flat_map(Goal::names)
                .chain(first_names());
            GoalMessage::Point(names.find(|name| *name == label)?)
        }
        None if name == "close" => GoalMessage::Close,
        None if name == "fold" => GoalMessage::Unfold(false),
        None if name == "unfold" => GoalMessage::Unfold(true),
        _ => return None,
    })
}

impl App {
    /// The goals the search lists for `text`, none in History.
    pub(crate) fn found_goals(&self, text: &str) -> Vec<&'static Goal> {
        let shown = self
            .shown_workspace()
            .filter(|_| self.shown_history().is_none());
        shown.map_or_else(Vec::new, |(workspace, _)| find(text, workspace.kind()))
    }

    /// The goals for the document on screen, none in History.
    pub(crate) fn listed_goals(&self) -> Vec<&'static Goal> {
        let shown = self
            .shown_workspace()
            .filter(|_| self.shown_history().is_none());
        shown.map_or_else(Vec::new, |(workspace, _)| {
            of_kind(workspace.kind()).collect()
        })
    }

    /// Looks at the document on screen for what the open goal still needs before its first step.
    pub(crate) fn sync_goal(&mut self) {
        let Some(goal) = self.goals.open else {
            return;
        };
        if self.active_tab != home::ActiveTab::Document {
            return;
        }
        let Some((workspace, show)) = self.shown_workspace() else {
            return;
        };
        // The tools of a part edited in place show inside the Assembly.
        let in_place = self.tab().is_some_and(|tab| tab.in_place().is_some());
        let inside = in_place && goal.start.kind() == Some(crate::workspaces::ASSEMBLY);
        let elsewhere = goal.start.elsewhere(workspace.kind()).filter(|_| !inside);
        let first = elsewhere.or_else(|| {
            let ahead = !self.goals.started;
            let facts = ahead.then(|| workspace.facts(show))?;
            goal.start.first(&facts, goal.begins_a_sketch())
        });
        self.goals.started |= first.is_none();
        self.goals.first = first;
    }

    pub(crate) fn update_goal(&mut self, message: &GoalMessage) -> iced::Task<Message> {
        match *message {
            GoalMessage::Open(goal) => {
                self.goals = Goals {
                    open: Some(goal),
                    unfolded: true,
                    measured: self.goals.measured,
                    ..Goals::default()
                };
            }
            GoalMessage::Close => {
                self.goals.open = None;
                self.goals.end_ring();
            }
            GoalMessage::Point(name) => {
                self.goals.ring = Some(name);
                self.goals.missing = None;
            }
            GoalMessage::Found(at) => {
                self.goals.control = at;
                if at.is_some() {
                    self.goals.missing = None;
                    self.goals.drawn = self.goals.ring;
                }
            }
            GoalMessage::Pressed => self.goals.end_ring(),
            GoalMessage::Missing => return self.reveal_control(),
            GoalMessage::Unfold(unfolded) => self.goals.unfolded = unfolded,
            GoalMessage::Measured { card, covers } => {
                self.around.card = Some(card);
                if covers {
                    self.goals.measured = Some(card.size());
                }
            }
        }
        iced::Task::none()
    }

    /// Opens what the control of the ring lies in, a tool gallery or the side panels, else says
    /// that it isn't there now.
    fn reveal_control(&mut self) -> iced::Task<Message> {
        let Some(name) = self.goals.ring else {
            return iced::Task::none();
        };
        // The user closed what the control lies in, which isn't opened again.
        if self.goals.drawn == Some(name) {
            self.goals.end_ring();
            return iced::Task::none();
        }
        let page = self.page();
        if texts().panels.contains(name) && !page.panels {
            return self.handle(Message::TogglePanels);
        }
        let listed = self
            .listed_groups()
            .iter()
            .flat_map(|group| &group.tools)
            .any(|tool| match tool.variants.as_slice() {
                [] => tool.label == name,
                variants => variants.iter().any(|variant| variant.label == name),
            });
        // The suggestion bar keeps the tiles it has no room for behind More, as the gallery does.
        let suggested = || {
            let shown = self.shown_workspace();
            let bar = shown.and_then(|(workspace, show)| workspace.panels(show).bar);
            bar.is_some_and(|bar| bar.suggestions.iter().any(|tile| tile.label == name))
        };
        if self.gallery.is_none() {
            let gallery = if listed {
                Some(Gallery::Toolbar)
            } else {
                suggested().then_some(Gallery::Suggestions)
            };
            if gallery.is_some() {
                return self.handle(Message::Gallery(gallery));
            }
        }
        self.goals.missing = Some(name);
        self.goals.end_ring();
        iced::Task::none()
    }

    /// Folds the card of a goal on a phone, where a sheet leaves the part no room beside it.
    pub(crate) const fn fold_goal(&mut self) {
        self.goals.unfolded = false;
    }

    /// The open goal, for the debug driver's `dump`.
    #[cfg(debug_driver)]
    pub(crate) fn debug_goal(&self) -> String {
        let Some(goal) = self.goals.open else {
            return "none".to_owned();
        };
        let first = self
            .goals
            .first
            .map_or_else(String::new, |first| format!(", first {first:?}"));
        let missing = self
            .goals
            .said_missing()
            .map_or_else(String::new, |name| format!(", {name} is not on the page"));
        let ring = self.goals.ring.zip(self.goals.control);
        let ring = ring.map_or_else(String::new, |(name, at)| {
            format!(
                ", ring around {name} at {} {}",
                at.center_x(),
                at.center_y()
            )
        });
        format!("{:?}{first}{missing}{ring}", goal.title)
    }
}
