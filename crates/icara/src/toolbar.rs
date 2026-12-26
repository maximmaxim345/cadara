//! Toolbar strips holding groups of buttons.

use crate::button::{sized_tool_button, tool_label, Look, STRIP_TOOL, TOUCH_TOOL};
use crate::help_tip::HelpTip;
use crate::icon::{inline_icon, Drawing, Icon};
use crate::menu::MenuItem;
use crate::overflow::anchored;
use crate::share_row::{share_row, Cell};
use crate::side_scroll::{side_scroll, side_scroll_fill, side_scroll_of};
use crate::theme::{
    button_style, toolbar_group_style, INVERSE_INK, RADIUS_MD, TEXT_CAPTION, TOOL_ICON,
};
use iced::widget::{container, row, text};
use iced::{Element, Point};

/// Fewest tools a group that scrolls keeps in view.
const MIN_TOOLS: usize = 3;

/// An outlined toolbar strip holding a row of buttons.
pub fn toolbar_group<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    container::Container::new(content)
        .style(toolbar_group_style)
        .padding(4)
}

/// Toolbar group with a small caption above it.
pub fn captioned_group<'a, Message: 'a>(
    caption: impl text::IntoFragment<'a>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    iced::widget::column![text(caption).size(TEXT_CAPTION), toolbar_group(content)]
        .spacing(1)
        .into()
}

/// How the document and the selection fit a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// The document lacks what the tool needs.
    Invalid,
    /// The tool opens with some inputs or none filled.
    Partial,
    /// The selection fills every input the tool needs.
    Complete,
}

/// What a tool does, shown once its tip has grown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolHelp {
    /// One to three drawings, from what the tool takes to what it makes. Two fit side by side.
    pub frames: &'static [Drawing],
    /// What it makes, then what to pick first.
    pub text: &'static str,
}

/// One button of a [`ToolGroup`].
#[derive(Debug, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent ways a button draws"
)]
pub struct Tool<Message> {
    pub icon: Icon,
    pub label: String,
    /// Armed, drawn filled in the accent color.
    pub active: bool,
    /// Drawn pressed in, like `Select` while no tool is armed or a toggle that is on.
    pub pressed: bool,
    /// Armed until ended, drawn with a lock mark.
    pub locked: bool,
    /// Disabled when `None`.
    pub on_press: Option<Message>,
    /// Shown on hover, e.g. why the tool is disabled, which a press also shows.
    pub tip: Option<String>,
    /// The key that runs the tool, shown on hover after the tip or else the label.
    pub key: Option<&'static str>,
    /// What the tool does, which its tip grows into.
    pub help: Option<ToolHelp>,
    /// [`Fit::Partial`] for an enabled tool and [`Fit::Invalid`] for a disabled one unless set.
    pub fit: Fit,
    /// Other ways to run the tool, listed by a chevron beside its button.
    pub variants: Vec<MenuItem<Message>>,
    /// Other names the tool search finds the tool by.
    pub search_names: &'static [&'static str],
    /// Ways to run the tool, or what belongs beside it, only the tool search lists.
    pub search_entries: Vec<SearchEntry<Message>>,
    /// Drawn as it is but taking no press or hover, like a tool under a dialog.
    pub inert: bool,
}

/// A row only the tool search lists, right after its tool and only running while that can.
#[derive(Debug, Clone)]
pub struct SearchEntry<Message> {
    /// The icon of the tool unless set.
    pub icon: Option<Icon>,
    pub label: String,
    /// Other names the tool search finds the row by.
    pub names: &'static [&'static str],
    /// More names that find only this row, beside `names` it shares with its tool.
    pub own_names: &'static [&'static str],
    /// Disabled when `None`.
    pub on_press: Option<Message>,
    /// Why the row is disabled while its tool can run.
    pub tip: Option<String>,
}

impl<Message> SearchEntry<Message> {
    pub fn new(
        label: impl Into<String>,
        names: &'static [&'static str],
        on_press: Option<Message>,
    ) -> Self {
        Self {
            icon: None,
            label: label.into(),
            names,
            own_names: &[],
            on_press,
            tip: None,
        }
    }

    #[must_use]
    pub const fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn tip(mut self, tip: Option<impl Into<String>>) -> Self {
        self.tip = tip.map(Into::into);
        self
    }

    /// Names that find this row and no other of its tool.
    #[must_use]
    pub const fn search_names(mut self, names: &'static [&'static str]) -> Self {
        self.own_names = names;
        self
    }

    /// The same row greyed with `reason` unless `keep` takes its message.
    #[must_use]
    pub fn greyed_unless(self, keep: &impl Fn(&Message) -> bool, reason: &str) -> Self {
        if self.on_press.as_ref().is_none_or(keep) {
            return self;
        }
        Self {
            on_press: None,
            tip: Some(reason.to_owned()),
            ..self
        }
    }

    fn map<B>(self, f: impl Fn(Message) -> B) -> SearchEntry<B> {
        SearchEntry {
            icon: self.icon,
            label: self.label,
            names: self.names,
            own_names: self.own_names,
            on_press: self.on_press.map(f),
            tip: self.tip,
        }
    }
}

impl<Message> Tool<Message> {
    pub fn new(
        icon: Icon,
        label: impl Into<String>,
        active: bool,
        on_press: Option<Message>,
    ) -> Self {
        Self {
            icon,
            label: label.into(),
            active,
            pressed: false,
            locked: false,
            fit: if on_press.is_some() {
                Fit::Partial
            } else {
                Fit::Invalid
            },
            on_press,
            tip: None,
            key: None,
            help: None,
            variants: Vec::new(),
            search_names: &[],
            search_entries: Vec::new(),
            inert: false,
        }
    }

    #[must_use]
    pub const fn fit(mut self, fit: Fit) -> Self {
        self.fit = fit;
        self
    }

    #[must_use]
    pub fn tip(mut self, tip: Option<impl Into<String>>) -> Self {
        self.tip = tip.map(Into::into);
        self
    }

    #[must_use]
    pub const fn key(mut self, key: &'static str) -> Self {
        self.key = Some(key);
        self
    }

    #[must_use]
    pub const fn help(mut self, help: Option<ToolHelp>) -> Self {
        self.help = help;
        self
    }

    /// `button`, the tool's own, with its tip: why it is disabled, what it leaves out or its
    /// name, and what it does once the pointer rests on it.
    pub(crate) fn hinted<'a, B: 'a>(&self, button: Element<'a, B>) -> Element<'a, B> {
        let keyed = |name: &str| {
            self.key
                .map_or_else(|| name.to_owned(), |key| format!("{name} ({key})"))
        };
        let disabled = self.on_press.is_none();
        let hint = match &self.tip {
            Some(reason) if disabled => reason.clone(),
            Some(tip) => keyed(tip),
            None if self.key.is_some() || self.help.is_some() => keyed(&self.label),
            None => return button,
        };
        let tipped = match self.help {
            Some(help) => crate::help_tip::help_tip(
                button,
                HelpTip {
                    hint: Some(hint),
                    reason: self.tip.clone(),
                    name: keyed(&self.label),
                    help,
                },
            ),
            None => crate::tooltip(button, hint),
        };
        match &self.tip {
            Some(reason) if disabled => crate::press_tip::press_tip(tipped, reason.clone()),
            _ => tipped,
        }
    }

    #[must_use]
    pub const fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = pressed;
        self
    }

    #[must_use]
    pub const fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    #[must_use]
    pub fn variants(mut self, variants: Vec<MenuItem<Message>>) -> Self {
        self.variants = variants;
        self
    }

    #[must_use]
    pub const fn inert(mut self, inert: bool) -> Self {
        self.inert = inert;
        self
    }

    #[must_use]
    pub const fn search_names(mut self, names: &'static [&'static str]) -> Self {
        self.search_names = names;
        self
    }

    #[must_use]
    pub fn search_entries(mut self, entries: Vec<SearchEntry<Message>>) -> Self {
        self.search_entries = entries;
        self
    }

    /// The same tool sending `f` of its message.
    pub fn map<B>(self, f: impl Fn(Message) -> B) -> Tool<B> {
        Tool {
            icon: self.icon,
            label: self.label,
            active: self.active,
            pressed: self.pressed,
            locked: self.locked,
            on_press: self.on_press.map(&f),
            tip: self.tip,
            key: self.key,
            help: self.help,
            fit: self.fit,
            variants: self.variants.into_iter().map(|item| item.map(&f)).collect(),
            search_names: self.search_names,
            search_entries: self
                .search_entries
                .into_iter()
                .map(|item| item.map(&f))
                .collect(),
            inert: self.inert,
        }
    }
}

/// A dropdown a toolbar opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropdown {
    /// The variants of the tool at index `tool` of the group at index `group`.
    Variants { group: usize, tool: usize },
}

/// A captioned group of toolbar buttons that scrolls its tools sideways when space is short.
#[derive(Debug, Clone)]
pub struct ToolGroup<Message> {
    pub caption: String,
    pub tools: Vec<Tool<Message>>,
    /// Gives up width only once every other group is down to its fewest tools.
    pub narrows_last: bool,
}

impl<Message: Clone> ToolGroup<Message> {
    pub fn new(caption: impl Into<String>, tools: Vec<Tool<Message>>) -> Self {
        Self {
            caption: caption.into(),
            tools,
            narrows_last: false,
        }
    }

    #[must_use]
    pub const fn narrows_last(mut self) -> Self {
        self.narrows_last = true;
        self
    }

    /// The same group sending `f` of its tools' messages.
    pub fn map<B>(self, f: impl Fn(Message) -> B) -> ToolGroup<B> {
        ToolGroup {
            caption: self.caption,
            tools: self.tools.into_iter().map(|tool| tool.map(&f)).collect(),
            narrows_last: self.narrows_last,
        }
    }

    /// A button per tool, in toolbar order, at least `touch_size` under touch density, with a
    /// chevron sending `on_open` of its index where the tool has variants.
    fn buttons<'a>(
        &self,
        on_open: impl Fn(usize, Point) -> Message + Clone + 'a,
        touch_size: iced::Size,
    ) -> Vec<Element<'a, Message>>
    where
        Message: 'a,
    {
        self.tools
            .iter()
            .enumerate()
            .map(|(index, tool)| {
                let button: Element<'a, Message> = sized_tool_button(
                    inline_icon(tool.icon, TOOL_ICON),
                    tool_label(tool.label.clone()).into(),
                    Look::from_flags(tool.active, tool.pressed),
                    tool.on_press.clone(),
                    touch_size,
                )
                .name(tool.label.clone())
                .active(tool.active || tool.pressed)
                .explains()
                .into();
                let button = if tool.locked {
                    let mark = container(crate::icon(Icon::Lock, 8.0, INVERSE_INK))
                        .align_right(iced::Length::Fill)
                        .padding([2, 2]);
                    iced::widget::stack![button, mark].into()
                } else {
                    button
                };
                let button = tool.hinted(button);
                let mark = |button| {
                    let button = if tool.inert {
                        crate::inert(button)
                    } else {
                        button
                    };
                    if tool.active {
                        crate::side_scroll::armed(button)
                    } else {
                        button
                    }
                };
                if tool.variants.is_empty() {
                    return mark(crate::hit_area(button));
                }
                let on_open = on_open.clone();
                let chevron = crate::button(
                    container(inline_icon(Icon::ChevronDown, 10.0)).center_y(iced::Length::Fill),
                )
                .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
                .padding([3.0, crate::density::padding(1.0, 10.0)])
                .height(iced::Length::Fill)
                .on_press(on_open(index, Point::ORIGIN));
                mark(crate::hit_area(
                    row![
                        button,
                        anchored(chevron, move |at| on_open(index, at)).below(tool.label.clone())
                    ]
                    .spacing(1)
                    .height(iced::Length::Shrink),
                ))
            })
            .collect()
    }

    /// The group of the toolbar named `toolbar`, scrolling its tools sideways when it gets less
    /// than their width.
    fn scrolling<'a>(
        &self,
        toolbar: &str,
        on_open: impl Fn(usize, Point) -> Message + Clone + 'a,
    ) -> Cell<'a, Message>
    where
        Message: 'a,
    {
        let tools = row(self
            .buttons(on_open.clone(), TOUCH_TOOL)
            .into_iter()
            .map(crate::finger_tap))
        .spacing(3);
        let minimum = (self.tools.len() > MIN_TOOLS).then(|| {
            captioned_group(
                self.caption.clone(),
                row(self
                    .buttons(on_open, TOUCH_TOOL)
                    .into_iter()
                    .take(MIN_TOOLS))
                .spacing(3),
            )
        });
        Cell {
            content: captioned_group(self.caption.clone(), side_scroll_of(toolbar, tools)),
            minimum,
            last: self.narrows_last,
        }
    }
}

/// Lays out `groups` in a row whose groups scroll their tools sideways
/// when it runs out of room, those that narrow last once the others show their fewest tools,
/// followed by `end` at its right end.
///
/// Once every group is down to its fewest tools the groups after the first
/// scroll sideways as a whole, while the first group and `end` stay in view.
/// Groups with other captions are another toolbar, which starts at its beginning.
/// `on_open` receives the variants dropdown and where it opens.
pub fn scrolling_toolbar<'a, Message: Clone + 'a>(
    groups: &[ToolGroup<Message>],
    end: Element<'a, Message>,
    on_open: impl Fn(Dropdown, Point) -> Message + Clone + 'a,
) -> Element<'a, Message> {
    let captions: Vec<_> = groups.iter().map(|group| group.caption.as_ref()).collect();
    let name = captions.join(" ");
    let mut cells: Vec<Cell<'a, Message>> = groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let on_open = on_open.clone();
            group.scrolling(&name, move |tool, at| {
                on_open(Dropdown::Variants { group: index, tool }, at)
            })
        })
        .collect();
    let mut toolbar = iced::widget::Row::new();
    if !cells.is_empty() {
        toolbar = toolbar.push(cells.remove(0).content);
    }
    toolbar
        .push(side_scroll_fill(&name, share_row(cells, GROUP_SPACING)))
        .push(end)
        .spacing(GROUP_SPACING)
        .align_y(iced::Alignment::End)
        .into()
}

/// Gap between the groups of a [`scrolling_toolbar`].
const GROUP_SPACING: f32 = 10.0;

/// Space around the buttons inside a [`tool_strip`].
const STRIP_PADDING: f32 = 5.0;
/// Height of a [`tool_strip`] at touch density.
pub const TOOL_STRIP_HEIGHT: f32 = 2.0f32.mul_add(STRIP_PADDING, STRIP_TOOL.height);

/// `tools` as one floating row `width` wide that scrolls sideways, like the suggestion bar it sits on.
///
/// `on_open` receives the index of the tool whose variants open and the point on the strip's
/// top edge above the tool's `▾`, for a menu opening upward.
pub fn tool_strip<'a, Message: Clone + 'a>(
    tools: Vec<Tool<Message>>,
    width: f32,
    on_open: impl Fn(usize, Point) -> Message + Clone + 'a,
) -> Element<'a, Message> {
    let group = ToolGroup::new("", tools);
    let above = move |tool, at: Point| {
        on_open(
            tool,
            Point::new(at.x, at.y + STRIP_PADDING - TOOL_STRIP_HEIGHT),
        )
    };
    let buttons = row(group
        .buttons(above, STRIP_TOOL)
        .into_iter()
        .map(crate::finger_tap))
    .spacing(3);
    container(side_scroll(buttons))
        .style(crate::theme::panel_style)
        .padding(STRIP_PADDING)
        .width(width)
        .height(TOOL_STRIP_HEIGHT)
        .into()
}
