//! What a workspace shows inside the shell's document page.

use iced::Element;

/// The workspace's layers of the document page, around the shell's header and title box.
pub struct Panels<'a, M> {
    /// Drawn on the viewport, under the header and the panels.
    pub annotations: Vec<Element<'a, M>>,
    /// Centered on the viewport while the data is empty.
    pub empty_state: Option<Element<'a, M>>,
    /// Under the shell's title box in the left column. When they don't fit, those with a folded
    /// form fold, the last first, then the first keeps a share of the column and the others scroll.
    pub side: Vec<SidePanel<'a, M>>,
    /// The controls under the view cube, which the shell's drawer covers.
    pub view_controls: Option<Element<'a, M>>,
    /// The open dialog, which the shell places beside the panels or as a sheet.
    pub dialog: Option<Dialog<'a, M>>,
    /// Above the panels, each placed by the workspace and kept in its slot while hidden.
    pub overlays: Vec<Element<'a, M>>,
    /// Whether one of `overlays` asks a question in the middle of the page.
    pub asks: bool,
    /// Entries the title box menu shows after Rename.
    pub title_menu: Vec<icara::MenuItem<M>>,
    /// The suggestion bar at the bottom of the viewport, none while `None`.
    pub bar: Option<SuggestionBar<M>>,
    /// The tools the shell shows in a strip on the suggestion bar where the window has no toolbar.
    pub strip: Vec<icara::Tool<M>>,
    /// The controls the shell shows on the suggestion bar, as wide as it.
    pub controls: Option<Controls<'a, M>>,
    /// A short notice the shell floats above the suggestion bar.
    pub notice: Option<Notice<M>>,
}

/// A line of text the shell floats, with its buttons beside it.
pub struct Notice<M> {
    pub text: String,
    pub buttons: Vec<(&'static str, M)>,
}

impl<M> From<String> for Notice<M> {
    fn from(text: String) -> Self {
        Self {
            text,
            buttons: Vec::new(),
        }
    }
}

impl<M> Notice<M> {
    /// The notice with `map` over its messages.
    #[must_use]
    pub fn map<N>(self, map: impl Fn(M) -> N) -> Notice<N> {
        Notice {
            text: self.text,
            buttons: (self.buttons.into_iter())
                .map(|(label, message)| (label, map(message)))
                .collect(),
        }
    }
}

impl<M> Default for Panels<'_, M> {
    /// Nothing over the viewport.
    fn default() -> Self {
        Self {
            annotations: Vec::new(),
            empty_state: None,
            side: Vec::new(),
            view_controls: None,
            dialog: None,
            overlays: Vec::new(),
            asks: false,
            title_menu: Vec::new(),
            bar: None,
            strip: Vec::new(),
            controls: None,
            notice: None,
        }
    }
}

/// A panel of the left column.
pub struct SidePanel<'a, M> {
    pub panel: Element<'a, M>,
    /// The panel folded to its title row, shown in its place while the panels don't fit.
    pub folded: Option<Element<'a, M>>,
}

impl<'a, M: 'a> SidePanel<'a, M> {
    /// The same panel with `f` around both of its forms.
    #[must_use]
    pub fn each<B>(self, f: impl Fn(Element<'a, M>) -> Element<'a, B>) -> SidePanel<'a, B> {
        SidePanel {
            panel: f(self.panel),
            folded: self.folded.map(f),
        }
    }

    /// The same panel sending `f` of its messages.
    #[must_use]
    pub fn map<B: 'a>(self, f: impl Fn(M) -> B + Clone + 'a) -> SidePanel<'a, B> {
        SidePanel {
            panel: self.panel.map(f.clone()),
            folded: self.folded.map(|folded| folded.map(f)),
        }
    }
}

impl<'a, M> From<Element<'a, M>> for SidePanel<'a, M> {
    fn from(panel: Element<'a, M>) -> Self {
        Self {
            panel,
            folded: None,
        }
    }
}

/// Controls of what the view shows, on the suggestion bar.
pub struct Controls<'a, M> {
    pub content: Element<'a, M>,
    /// The height `content` takes, which the view counts as covered.
    pub height: f32,
}

/// A dialog of a workspace and how the shell tells it the size it got.
pub struct Dialog<'a, M> {
    pub content: icara::Dialog<'a, M>,
    /// Changes whenever another dialog shows, so the shell measures it anew.
    pub key: u64,
    /// The message for the dialog's size, `None` when the workspace doesn't need it.
    pub resized: Option<Box<dyn Fn(iced::Size) -> M + 'a>>,
    /// While it shows, only the dialog and Undo and Redo take presses and keys on the page.
    pub modal: bool,
    /// The view and the workspace's panels take presses beside a modal dialog that picks from
    /// them, the workspace leaving out what it doesn't pick.
    pub picks: bool,
    /// What Enter does while the dialog is modal. The workspace's shortcuts get no key then.
    pub enter: Option<M>,
}

impl<'a, M: 'a> Dialog<'a, M> {
    /// `content` measured again whenever `key` changes, sending `resized` of its size.
    #[must_use]
    pub fn measured(
        content: icara::Dialog<'a, M>,
        key: &impl std::hash::Hash,
        resized: impl Fn(iced::Size) -> M + 'a,
    ) -> Self {
        Self::unmeasured(content).measure(key, resized)
    }

    #[must_use]
    pub const fn unmeasured(content: icara::Dialog<'a, M>) -> Self {
        Self {
            content,
            key: 0,
            resized: None,
            modal: false,
            picks: false,
            enter: None,
        }
    }

    /// The dialog measured again whenever `key` changes, sending `resized` of its size.
    #[must_use]
    pub fn measure(
        mut self,
        key: &impl std::hash::Hash,
        resized: impl Fn(iced::Size) -> M + 'a,
    ) -> Self {
        self.key = icara::dialog::key_of(key);
        self.resized = Some(Box::new(resized));
        self
    }

    #[must_use]
    pub const fn modal(mut self) -> Self {
        self.modal = true;
        self
    }

    /// A [`Self::modal`] dialog with [`Self::picks`].
    #[must_use]
    pub const fn picking(mut self) -> Self {
        self.modal = true;
        self.picks = true;
        self
    }

    /// Enter sends `message` while the dialog is modal.
    #[must_use]
    pub fn on_enter(mut self, message: Option<M>) -> Self {
        self.enter = message;
        self
    }

    /// The same dialog sending `f` of its messages.
    pub fn map<B: 'a>(self, f: impl Fn(M) -> B + Clone + 'a) -> Dialog<'a, B> {
        let resized = self.resized.map(|resized| {
            let f = f.clone();
            Box::new(move |size| f(resized(size))) as Box<dyn Fn(iced::Size) -> B + 'a>
        });
        let enter = self.enter.map(&f);
        Dialog {
            content: self.content.map(f),
            key: self.key,
            resized,
            modal: self.modal,
            picks: self.picks,
            enter,
        }
    }
}

/// What the suggestion bar shows.
#[derive(Debug, Clone)]
pub struct SuggestionBar<M> {
    /// The name of the selection, or of the armed tool.
    pub label: String,
    /// Under the label: the armed tool's prompt or the state of what is shown.
    pub detail: Option<String>,
    /// Every action that fits, in order. The bar shows the first ones it has room for.
    pub suggestions: Vec<Suggestion<M>>,
    /// Whether the suggestions act on a selection. Otherwise they say what to do next.
    pub selected: bool,
    /// Ends the armed tool, shown as the first tile.
    pub done: Option<M>,
    /// The armed tool's picks in pick order.
    pub picks: Vec<icara::suggestion_bar::PickChip>,
    /// A drag runs, so the bar greys and takes no presses.
    pub busy: bool,
}

impl<M> SuggestionBar<M> {
    /// What the actions are called, in their order.
    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.suggestions.iter().map(|action| action.label.as_str())
    }

    /// The same bar sending `f` of its messages.
    pub fn map<B>(self, f: impl Fn(M) -> B) -> SuggestionBar<B> {
        SuggestionBar {
            label: self.label,
            detail: self.detail,
            done: self.done.map(&f),
            picks: self.picks,
            suggestions: self
                .suggestions
                .into_iter()
                .map(|suggestion| suggestion.map(&f))
                .collect(),
            selected: self.selected,
            busy: self.busy,
        }
    }
}

/// One action of the suggestion bar.
#[derive(Debug, Clone)]
pub struct Suggestion<M> {
    pub label: String,
    pub icon: icara::Icon,
    /// `None` greys the tile, keeping the place of an action the selection can't take now.
    pub message: Option<M>,
    /// Why a greyed tile is greyed, shown as its tip.
    pub reason: Option<String>,
}

impl<M> Suggestion<M> {
    /// The same suggestion sending `f` of its message.
    pub fn map<B>(self, f: impl Fn(M) -> B) -> Suggestion<B> {
        Suggestion {
            label: self.label,
            icon: self.icon,
            message: self.message.map(f),
            reason: self.reason,
        }
    }
}

/// The shell's history group as the workspace sees it.
#[derive(Debug, Clone)]
pub struct History<M> {
    /// Caption of the group, like "Document" or "Sketch".
    pub label: &'static str,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Why Undo is greyed out, shown on hover instead of its shortcut.
    pub undo_tip: Option<std::borrow::Cow<'static, str>>,
    /// Why Redo is greyed out, shown on hover instead of its shortcut.
    pub redo_tip: Option<std::borrow::Cow<'static, str>>,
    /// What Undo takes back, named in its tip.
    pub undo_name: Option<String>,
    /// What Redo brings back, named in its tip.
    pub redo_name: Option<String>,
    /// What the group's Export button sends, no button while `None`.
    pub export: Option<M>,
    /// Why Export is greyed out, shown on hover.
    pub export_tip: Option<&'static str>,
    /// What the group's Print button sends, no button while `None`.
    pub print: Option<M>,
    /// Why Print is greyed out, shown on hover.
    pub print_tip: Option<&'static str>,
    /// Ends the open sketch, shown as `Finish` before Undo where Undo and Redo float, none while `None`.
    pub finish: Option<M>,
    /// Whether `finish` takes presses, greyed out while not.
    pub can_finish: bool,
}

impl<M> History<M> {
    /// The same group sending `f` of its messages.
    pub fn map<B>(self, f: impl Fn(M) -> B) -> History<B> {
        History {
            label: self.label,
            can_undo: self.can_undo,
            can_redo: self.can_redo,
            undo_tip: self.undo_tip,
            redo_tip: self.redo_tip,
            undo_name: self.undo_name,
            redo_name: self.redo_name,
            export: self.export.map(&f),
            export_tip: self.export_tip,
            print: self.print.map(&f),
            print_tip: self.print_tip,
            finish: self.finish.map(f),
            can_finish: self.can_finish,
        }
    }
}
