//! Toolbar strips holding groups of buttons.

use crate::button::{sized_tool_button, tool_label, tool_width, Look, STRIP_TOOL, TOUCH_TOOL};
use crate::help_tip::HelpTip;
use crate::icon::{inline_icon, Drawing, Icon};
use crate::menu::{menu_item, MenuItem};
use crate::overflow::anchored;
use crate::theme::{
    button_style, toolbar_group_style, INVERSE_INK, RADIUS_MD, TEXT_CAPTION, TOOL_ICON,
};
use crate::words;
use iced::widget::{container, row, text};
use iced::{Element, Point};

/// Space between the buttons of a group.
const TOOL_SPACING: f32 = 3.0;
/// Space around the buttons inside a [`toolbar_group`].
const GROUP_PADDING: f32 = 4.0;
/// Space between a [`toolbar_group`] and a menu opened from it.
const MENU_GAP: f32 = 2.0;
/// Space between a tool's button and its chevron.
const CHEVRON_SPACING: f32 = 1.0;
const CHEVRON_ICON: f32 = 10.0;
const CHEVRON_PADDING: f32 = 1.0;

/// An outlined toolbar strip holding a row of buttons.
pub fn toolbar_group<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    container::Container::new(content)
        .style(toolbar_group_style)
        .padding(GROUP_PADDING)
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
    /// Up to three drawings, from what the tool takes to what it makes. Two fit side by side.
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
    /// What its tip calls the tool where that says more than the label, like the kind of a `Rect`.
    pub title: Option<&'static str>,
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
    /// Its place among the tools of its toolbar when they don't all fit: the highest leaves the row first.
    pub place: usize,
    /// Listed by the tool gallery and the tool search only, with no toolbar button.
    pub gallery_only: bool,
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
            title: None,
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
            place: usize::MAX,
            gallery_only: false,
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
    pub const fn title(mut self, title: &'static str) -> Self {
        self.title = Some(title);
        self
    }

    /// What a tip calls the tool.
    pub(crate) fn named(&self) -> &str {
        self.title.unwrap_or(&self.label)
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
            let key = self.key.filter(|_| !crate::pointer::words_for_finger());
            key.map_or_else(|| name.to_owned(), |key| format!("{name} ({key})"))
        };
        let disabled = self.on_press.is_none();
        let hint = match &self.tip {
            Some(reason) if disabled => reason.clone(),
            Some(tip) => keyed(tip),
            None if self.key.is_some() || self.title.is_some() || self.help.is_some() => {
                keyed(self.named())
            }
            None => return button,
        };
        let tipped = match self.help {
            Some(help) => crate::help_tip::help_tip(
                button,
                &HelpTip {
                    hint: Some(hint),
                    reason: self.tip.clone(),
                    name: keyed(self.named()),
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
    pub const fn gallery_only(mut self) -> Self {
        self.gallery_only = true;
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
            title: self.title,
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
            place: self.place,
            gallery_only: self.gallery_only,
        }
    }
}

/// A dropdown a toolbar opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropdown {
    /// The variants of the tool at index `tool` of the group at index `group`.
    Variants { group: usize, tool: usize },
    /// The tools of the group at index `group` that left its row, while `kept` tools stay in the toolbar.
    More { group: usize, kept: usize },
}

/// A captioned group of toolbar buttons, whose tools move into a menu when space is short.
#[derive(Debug, Clone)]
pub struct ToolGroup<Message> {
    pub caption: String,
    pub tools: Vec<Tool<Message>>,
    /// The headings of the tools in the gallery and the `more` menu, see `ToolGroup::sections`.
    pub sections: Vec<(&'static str, Vec<&'static str>)>,
}

/// A heading and the labels of the tools under it, in order.
pub type Section<'a> = (&'static str, &'a [&'static str]);

impl<Message: Clone> ToolGroup<Message> {
    pub fn new(caption: impl Into<String>, tools: Vec<Tool<Message>>) -> Self {
        Self {
            caption: caption.into(),
            tools,
            sections: Vec::new(),
        }
    }

    /// Lists the tools under the headings of `sections` in the gallery and the `more` menu. The row
    /// keeps its order.
    #[must_use]
    pub fn sections(mut self, sections: &[Section]) -> Self {
        let sections = sections.iter();
        self.sections = (sections.map(|(heading, labels)| (*heading, labels.to_vec()))).collect();
        self
    }

    /// The `tools` of the group under their headings, first those of no section.
    pub(crate) fn by_section(&self, tools: &[usize]) -> Vec<(Option<&'static str>, Vec<usize>)> {
        let called =
            |label: &str| (tools.iter().copied()).find(|&tool| self.tools[tool].label == label);
        let listed =
            |label: &str| (self.sections.iter()).any(|(_, labels)| labels.contains(&label));
        let rest = (tools.iter().copied())
            .filter(|&tool| !listed(&self.tools[tool].label))
            .collect();
        std::iter::once((None, rest))
            .chain(self.sections.iter().map(|(heading, labels)| {
                let tools = labels.iter().filter_map(|label| called(label)).collect();
                (Some(*heading), tools)
            }))
            .filter(|(_, tools): &(_, Vec<usize>)| !tools.is_empty())
            .collect()
    }

    /// What each tool of the group and each variant is called and explained as, in the order the
    /// gallery shows them.
    #[must_use]
    pub fn explanations(&self) -> Vec<(String, Option<ToolHelp>)> {
        self.tools
            .iter()
            .flat_map(crate::gallery::tiles_of)
            .map(|tile| (tile.label.to_owned(), tile.help))
            .collect()
    }

    /// The tools under each heading they are listed under in the gallery, first those under none.
    #[must_use]
    pub fn headings(&self) -> Vec<(Option<&'static str>, Vec<&str>)> {
        let all: Vec<_> = (0..self.tools.len()).collect();
        self.by_section(&all)
            .into_iter()
            .map(|(heading, tools)| {
                let labels = tools.iter().map(|&tool| self.tools[tool].label.as_str());
                (heading, labels.collect())
            })
            .collect()
    }

    /// The same group sending `f` of its tools' messages.
    pub fn map<B>(self, f: impl Fn(Message) -> B) -> ToolGroup<B> {
        ToolGroup {
            caption: self.caption,
            tools: self.tools.into_iter().map(|tool| tool.map(&f)).collect(),
            sections: self.sections,
        }
    }

    /// Whether the group's menu lists the variants of its tools, whose chevrons are too wide for a row under touch density.
    fn lists_variants(&self) -> bool {
        crate::density::touch() && self.tools.iter().any(|tool| !tool.variants.is_empty())
    }

    /// The button opening the tools at `hidden`, `None` for a group with nothing to open. While
    /// one of them is armed it shows that tool and a press does what a press on the tool does.
    fn more(&self, hidden: &[usize]) -> Option<Tool<Message>> {
        if hidden.is_empty() && !self.lists_variants() {
            return None;
        }
        let (label, tip) = match hidden.len() {
            0 => (
                words::controls_more().to_owned(),
                words::controls_more_in_group(&self.caption),
            ),
            count if count == self.tools.len() => (
                words::controls_tools_count(count),
                words::controls_tools_count_in_group(count, &self.caption),
            ),
            count => (
                words::controls_more_count(count),
                words::controls_more_count_in_group(count, &self.caption),
            ),
        };
        let tools = || hidden.iter().map(|&index| &self.tools[index]);
        let more = Tool {
            pressed: tools().any(|tool| tool.pressed),
            inert: self.tools.iter().all(|tool| tool.inert),
            ..Tool::new(Icon::ChevronDown, label, false, None)
        };
        Some(match tools().find(|tool| tool.active) {
            Some(armed) => more.standing_for(armed),
            None => more.tip(Some(tip)),
        })
    }

    /// The entries of the menu listing the tools at `hidden` under their headings, with their key,
    /// or why they are greyed, and under touch density the variants of the tools still in the row.
    fn more_items(&self, hidden: &[usize]) -> Vec<MenuItem<Message>> {
        let touch = crate::density::touch();
        let marks = hidden
            .iter()
            .any(|&index| self.tools[index].active || self.tools[index].pressed);
        let entry = |index: usize| {
            let tool = &self.tools[index];
            let greyed = tool.on_press.is_none();
            // A finger can't hover a submenu open, so its press opens it.
            let on_press = tool
                .on_press
                .clone()
                .filter(|_| tool.variants.is_empty() || !touch);
            let mut item = menu_item(tool.label.clone(), on_press)
                .icon(tool.icon)
                .help(tool.help);
            if let Some(key) = tool.key {
                item = item.shortcut(key);
            }
            if marks {
                item = item.checked(tool.active || tool.pressed);
            }
            match &tool.tip {
                Some(reason) if greyed => item.detail(reason.clone()),
                _ if greyed => item,
                _ => item.submenu(tool.variants.clone()),
            }
        };
        let tools = self
            .by_section(hidden)
            .into_iter()
            .flat_map(|(heading, tools)| {
                let heading = heading.map(crate::menu::menu_heading);
                heading.into_iter().chain(tools.into_iter().map(entry))
            });
        let shown = self
            .tools
            .iter()
            .enumerate()
            .filter(|(index, _)| touch && !hidden.contains(index));
        let variants = shown.filter_map(|(_, tool)| {
            let kinds = |submenu| {
                menu_item(words::controls_kinds(&tool.label), None)
                    .icon(tool.icon)
                    .submenu(submenu)
            };
            let other = match &tool.variants[..] {
                [] => return None,
                [first, second] if first.checked == Some(true) => second.clone(),
                [first, _] => first.clone(),
                variants if tool.on_press.is_some() => kinds(variants.to_vec()),
                _ => kinds(Vec::new()),
            };
            Some(match &tool.tip {
                Some(reason) if tool.on_press.is_none() => other.detail(reason.clone()),
                _ => other,
            })
        });
        let mut items: Vec<_> = tools.collect();
        let mut variants = variants.peekable();
        // They belong to no heading.
        if !self.sections.is_empty() && !items.is_empty() && variants.peek().is_some() {
            items.push(crate::menu_separator());
        }
        items.extend(variants);
        items
    }

    /// The width of the group in its row with the tools at `hidden` in its menu.
    fn width(&self, hidden: &[usize]) -> f32 {
        let touch = crate::density::touch();
        let tools = self
            .tools
            .iter()
            .enumerate()
            .filter(|(index, _)| !hidden.contains(index))
            .map(|(_, tool)| {
                let chevron = if touch || tool.variants.is_empty() {
                    0.0
                } else {
                    2.0f32.mul_add(CHEVRON_PADDING, CHEVRON_SPACING + CHEVRON_ICON)
                };
                tool_width(&tool.label, TOUCH_TOOL) + chevron
            })
            .chain(
                self.more(hidden)
                    .map(|more| tool_width(&more.label, TOUCH_TOOL)),
            );
        let (count, width) =
            tools.fold((0.0, 0.0), |(count, sum), width| (count + 1.0, sum + width));
        let row = TOOL_SPACING.mul_add(count - 1.0, width);
        2.0f32
            .mul_add(GROUP_PADDING, row)
            .max(crate::text_width(&self.caption, TEXT_CAPTION))
    }

    /// The group at index `group` of its toolbar with the tools at `hidden` behind its `more` button.
    fn row<'a>(
        &self,
        group: usize,
        kept: usize,
        hidden: &[usize],
        on_open: &(impl Fn(Dropdown, Point) -> Message + Clone + 'a),
    ) -> Element<'a, Message>
    where
        Message: 'a,
    {
        let on_open = {
            let on_open = on_open.clone();
            move |menu, at| on_open(menu, at + iced::Vector::new(0.0, GROUP_PADDING + MENU_GAP))
        };
        let lists_variants = self.lists_variants();
        let tools = self.tools.iter().enumerate();
        let shown = tools
            .filter(|(index, _)| !hidden.contains(index))
            .map(|(tool, button)| {
                let on_open = on_open.clone();
                button.button(
                    &button.label,
                    (!lists_variants && !button.variants.is_empty())
                        .then_some(move |at| on_open(Dropdown::Variants { group, tool }, at)),
                    TOUCH_TOOL,
                )
            });
        let more = self.more(hidden).map(|mut more| {
            let on_open = on_open.clone();
            let open = move |at| on_open(Dropdown::More { group, kept }, at);
            // Two groups may hide as many tools, so the keyboard needs more than the label.
            let name = more.tip.clone().unwrap_or_else(|| more.label.clone());
            let opens = more.on_press.is_none();
            if opens {
                more.on_press = Some(open(Point::ORIGIN));
            }
            let button = more.button(&name, None::<fn(Point) -> Message>, TOUCH_TOOL);
            let button = if opens && !more.inert {
                anchored(button, open).below(name).into()
            } else {
                button
            };
            container(button).id(more_id(&self.caption)).into()
        });
        captioned_group(
            self.caption.clone(),
            row(shown.chain(more).map(crate::finger_tap)).spacing(TOOL_SPACING),
        )
    }
}

impl<Message: Clone> Tool<Message> {
    /// This button of a menu while `armed`, a tool of that menu, runs.
    fn standing_for(self, armed: &Self) -> Self {
        Self {
            icon: armed.icon,
            active: true,
            pressed: false,
            locked: armed.locked,
            on_press: armed.on_press.clone(),
            tip: Some(armed.label.clone()),
            key: armed.key,
            ..self
        }
    }

    /// The tool's button called `name` by the keyboard, at least `touch_size` under touch density, with a chevron sending
    /// `on_open` where its variants open.
    fn button<'a>(
        &self,
        name: &str,
        on_open: Option<impl Fn(Point) -> Message + 'a>,
        touch_size: iced::Size,
    ) -> Element<'a, Message>
    where
        Message: 'a,
    {
        let button: Element<'a, Message> = sized_tool_button(
            inline_icon(self.icon, TOOL_ICON),
            tool_label(self.label.clone()).into(),
            Look::from_flags(self.active, self.pressed),
            self.on_press.clone(),
            touch_size,
        )
        .name(name.to_owned())
        .active(self.active || self.pressed)
        .explains()
        .into();
        let button = if self.locked {
            let mark = container(crate::icon(Icon::Lock, 8.0, INVERSE_INK))
                .align_right(iced::Length::Fill)
                .padding([2, 2]);
            iced::widget::stack![button, mark].into()
        } else {
            button
        };
        let button = self.hinted(button);
        let mark = |button| {
            if self.inert {
                crate::inert(button)
            } else {
                button
            }
        };
        let Some(on_open) = on_open else {
            return mark(crate::hit_area(button));
        };
        let chevron = crate::button(
            container(inline_icon(Icon::ChevronDown, CHEVRON_ICON)).center_y(iced::Length::Fill),
        )
        .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
        .padding([3.0, crate::density::padding(CHEVRON_PADDING, 10.0)])
        .height(iced::Length::Fill)
        .on_press(on_open(Point::ORIGIN));
        mark(crate::hit_area(
            row![button, anchored(chevron, on_open).below(name.to_owned())]
                .spacing(CHEVRON_SPACING)
                .height(iced::Length::Shrink),
        ))
    }
}

/// Names the `more` button of the group captioned `caption`, for pointing at a tool that left the row.
#[must_use]
pub fn more_id(caption: &str) -> iced::widget::Id {
    iced::widget::Id::from(format!("icara-more-{caption}"))
}

/// The tools of each of `groups` that leave its row while `kept` tools stay, by their index.
///
/// The first group keeps its tools, and so does a group that would hide a single one, which
/// needs no more room than the button in its place, unless that button shows anyway for the
/// variants of its tools.
#[must_use]
pub fn hidden_tools<Message: Clone>(groups: &[ToolGroup<Message>], kept: usize) -> Vec<Vec<usize>> {
    let mut order: Vec<(usize, usize, usize)> = groups
        .iter()
        .enumerate()
        .skip(1)
        .flat_map(|(at, group)| {
            let tools = group.tools.iter().enumerate();
            tools.map(move |(index, tool)| (tool.place, at, index))
        })
        .collect();
    order.sort_unstable();
    let mut hidden = vec![Vec::new(); groups.len()];
    for (_, group, tool) in order.into_iter().skip(kept) {
        hidden[group].push(tool);
    }
    for (group, hidden) in groups.iter().zip(&mut hidden) {
        if hidden.len() == 1 && !group.lists_variants() {
            hidden.clear();
        }
        hidden.sort_unstable();
    }
    hidden
}

/// The most tools of `groups` after the first that fit a row `room` wide.
fn kept_tools<Message: Clone>(groups: &[ToolGroup<Message>], room: f32) -> usize {
    let tools = groups.iter().skip(1).map(|group| group.tools.len()).sum();
    (0..=tools)
        .rev()
        .find(|&kept| {
            let hidden = hidden_tools(groups, kept);
            let cells = groups.iter().zip(&hidden).skip(1);
            let width: f32 = cells
                .map(|(group, hidden)| group.width(hidden) + GROUP_SPACING)
                .sum();
            // The widths are rounded up by less than a pixel when laid out.
            width - GROUP_SPACING + 1.0 <= room
        })
        .unwrap_or(0)
}

/// The menu of the group at index `group` of `groups` while `kept` tools stay in the toolbar.
#[must_use]
pub fn more_menu<Message: Clone>(
    groups: &[ToolGroup<Message>],
    group: usize,
    kept: usize,
) -> Vec<MenuItem<Message>> {
    groups
        .get(group)
        .zip(hidden_tools(groups, kept).get(group))
        .map_or_else(Vec::new, |(group, hidden)| group.more_items(hidden))
}

/// Lays out `groups` in a row followed by `end` at its right end.
///
/// The first group stays whole. When the tools of the others don't all fit, those with the
/// highest [`Tool::place`] leave the row, and each group that lost some ends in a button opening
/// a menu of them. `on_open` receives the menu to open and where it opens.
pub fn fitting_toolbar<'a, Message: Clone + 'a>(
    groups: Vec<ToolGroup<Message>>,
    end: Element<'a, Message>,
    on_open: impl Fn(Dropdown, Point) -> Message + Clone + 'a,
) -> Element<'a, Message> {
    let first = groups.first().map(|group| group.row(0, 0, &[], &on_open));
    let rest = iced::widget::responsive(move |room| {
        let kept = kept_tools(&groups, room.width);
        let hidden = hidden_tools(&groups, kept);
        let cells = groups.iter().zip(&hidden).enumerate().skip(1);
        row(cells.map(|(index, (group, hidden))| group.row(index, kept, hidden, &on_open)))
            .spacing(GROUP_SPACING)
            .into()
    })
    .height(iced::Length::Shrink);
    iced::widget::Row::new()
        .push(first)
        .push(rest)
        .push(end)
        .spacing(GROUP_SPACING)
        .align_y(iced::Alignment::End)
        .into()
}

/// Gap between the groups of a [`fitting_toolbar`].
const GROUP_SPACING: f32 = 10.0;

/// Space around the buttons inside a [`tool_strip`].
const STRIP_PADDING: f32 = 5.0;
/// Height of a [`tool_strip`] at touch density.
pub const TOOL_STRIP_HEIGHT: f32 = 2.0f32.mul_add(STRIP_PADDING, STRIP_TOOL.height);

/// Names the `More` button of a [`tool_strip`], for pointing at a tool outside the strip.
pub const STRIP_MORE: iced::widget::Id = iced::widget::Id::new("icara-strip-more");

/// `tools` and a `More` button as one floating row `width` wide that never moves, on the suggestion bar.
///
/// `more` opens the other tools, `open` while they show. While `running`, a tool outside the row,
/// is armed, the button shows it and a press does what a press on the tool does.
pub fn tool_strip<'a, Message: Clone + 'a>(
    tools: Vec<Tool<Message>>,
    running: Option<&Tool<Message>>,
    more: Message,
    open: bool,
    width: f32,
) -> Element<'a, Message> {
    let more = Tool::new(Icon::Tools, words::controls_more(), false, Some(more)).pressed(open);
    let more = match running {
        Some(running) => more.standing_for(running),
        None => more,
    };
    let tools: Vec<_> = tools.into_iter().chain([more]).collect();
    let natural = |tool: &Tool<Message>| tool_width(&tool.label, STRIP_TOOL);
    #[allow(
        clippy::cast_precision_loss,
        reason = "a strip holds a handful of tools"
    )]
    let count = tools.len() as f32;
    let used = TOOL_SPACING.mul_add(count - 1.0, tools.iter().map(natural).sum());
    let spare = (2.0f32.mul_add(-STRIP_PADDING, width) - used).max(0.0) / count;
    let buttons = tools.iter().enumerate().map(|(index, tool)| {
        let size = iced::Size::new(natural(tool) + spare, STRIP_TOOL.height);
        let button = |name| tool.button(name, None::<fn(Point) -> Message>, size);
        crate::finger_tap(if index + 1 == tools.len() {
            let name = running.map_or(&tool.label, |running| &running.label);
            container(button(name)).id(STRIP_MORE).into()
        } else {
            button(&tool.label)
        })
    });
    container(row(buttons).spacing(TOOL_SPACING))
        .style(crate::theme::panel_style)
        .padding(STRIP_PADDING)
        .width(width)
        .height(TOOL_STRIP_HEIGHT)
        .into()
}
